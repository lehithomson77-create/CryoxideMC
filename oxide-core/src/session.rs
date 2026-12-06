//! One connection to a server: logging in, the configuration phase, and the
//! game phase (for now: staying connected and chatting).

use std::io;
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::conn::{Inbound, Writer};
use crate::game::Game;
use crate::proto::ids::{config_cb, config_sb, login_cb, play_cb, play_sb, GAME_VERSION};
use crate::proto::packets::{self as p, ChatLine};
use crate::proto::wire::{Reader, WireError};
use crate::{auth, crypto, emit, Event};

pub enum Profile {
    Online(auth::Account),
    Offline { name: String },
}

impl Profile {
    fn name(&self) -> &str {
        match self {
            Profile::Online(a) => &a.name,
            Profile::Offline { name } => name,
        }
    }
}

const LOGIN: u8 = 0;
const CONFIG: u8 = 1;
const PLAY: u8 = 2;

/// How many signed messages we let pile up before acknowledging them.
const ACK_EVERY: i32 = 64;

pub struct Shared {
    phase: AtomicU8,
    pending_acks: AtomicI32,
    closing: AtomicBool,
}

/// What the rest of the app holds on to while a connection is open.
pub struct Handle {
    writer: Arc<Mutex<Writer>>,
    shared: Arc<Shared>,
    stream: TcpStream,
}

impl Handle {
    fn send(&self, packet: &[u8]) {
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.send(packet);
        }
    }

    /// Sends a chat line, or a command when it starts with `/`.
    pub fn send_chat(&self, text: &str) {
        if self.shared.phase.load(Ordering::SeqCst) != PLAY {
            return;
        }
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let text: String = text.chars().take(256).collect();
        if let Some(command) = text.strip_prefix('/') {
            self.send(&p::chat_command(command));
        } else {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let offset = self.shared.pending_acks.swap(0, Ordering::SeqCst);
            self.send(&p::chat_message(&text, now_ms, crypto::random_i64(), offset));
        }
    }

    pub fn accept_code_of_conduct(&self) {
        if self.shared.phase.load(Ordering::SeqCst) == CONFIG {
            self.send(&p::config_accept_code_of_conduct());
        }
    }

    pub fn disconnect(&self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

#[derive(Debug)]
enum End {
    /// The server told us why.
    Kicked(String),
    /// Something went wrong on our side or in the network.
    Error(String),
}

impl From<io::Error> for End {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                End::Error("Timed out: the server stopped responding.".into())
            }
            _ => End::Error(e.to_string()),
        }
    }
}

impl From<WireError> for End {
    fn from(e: WireError) -> Self {
        End::Error(format!("Couldn't read a packet from the server: {e}"))
    }
}

fn status(text: impl Into<String>) {
    emit(Event::Status { text: text.into() });
}

fn connect_tcp(host: &str, port: u16) -> Result<TcpStream, String> {
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|_| format!("Couldn't find the server \"{host}\". Check the address."))?
        .collect();
    let mut last = String::from("no addresses");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(10)) {
            Ok(s) => return Ok(s),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("Couldn't connect to {host}:{port} ({last})."))
}

/// Runs a whole connection on the calling thread. `register` is handed the
/// handle once the socket is open, so chat can be sent while we read.
pub fn run(host: String, port: u16, profile: Profile, register: impl FnOnce(Handle)) {
    status(format!("Connecting to {host}…"));
    let stream = match connect_tcp(&host, port) {
        Ok(s) => s,
        Err(e) => {
            emit(Event::Disconnected { reason: e });
            return;
        }
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(45)));

    let (write_half, read_half, control) = match (stream.try_clone(), stream.try_clone()) {
        (Ok(a), Ok(b)) => (a, b, stream),
        _ => {
            emit(Event::Disconnected {
                reason: "Couldn't set up the connection.".into(),
            });
            return;
        }
    };
    let writer = Arc::new(Mutex::new(Writer::new(write_half)));
    let shared = Arc::new(Shared {
        phase: AtomicU8::new(LOGIN),
        pending_acks: AtomicI32::new(0),
        closing: AtomicBool::new(false),
    });
    register(Handle {
        writer: writer.clone(),
        shared: shared.clone(),
        stream: control,
    });

    let mut session = Session {
        inbound: Inbound::new(read_half),
        writer,
        shared: shared.clone(),
        host,
        port,
        profile,
        loaded_sent: false,
        dims: Vec::new(),
        current_dim: String::new(),
        game: None,
    };
    let end = session.drive();
    if let Some(game) = session.game.take() {
        game.stop();
        crate::end_game(&game);
    }
    let reason = if shared.closing.load(Ordering::SeqCst) {
        "Disconnected.".to_string()
    } else {
        match end {
            End::Kicked(r) => r,
            End::Error(r) => r,
        }
    };
    emit(Event::Disconnected { reason });
}

struct Session {
    inbound: Inbound,
    writer: Arc<Mutex<Writer>>,
    shared: Arc<Shared>,
    host: String,
    port: u16,
    profile: Profile,
    loaded_sent: bool,
    /// The `dimension_type` registry: bottom, height and name, in order.
    dims: Vec<(i32, i32, String)>,
    current_dim: String,
    game: Option<std::sync::Arc<Game>>,
}

impl Session {
    fn send(&self, packet: &[u8]) -> Result<(), End> {
        self.writer
            .lock()
            .map_err(|_| End::Error("connection lock poisoned".into()))?
            .send(packet)
            .map_err(End::from)
    }

    fn drive(&mut self) -> End {
        if let Err(e) = self.login() {
            return e;
        }
        if let Err(e) = self.configure() {
            return e;
        }
        match self.play() {
            Ok(()) => End::Error("Disconnected.".into()),
            Err(e) => e,
        }
    }

    fn login(&mut self) -> Result<(), End> {
        status("Logging in…");
        self.send(&p::handshake(&self.host, self.port))?;
        let uuid = match &self.profile {
            Profile::Online(a) => a.uuid,
            Profile::Offline { .. } => 0,
        };
        self.send(&p::login_hello(self.profile.name(), uuid))?;

        loop {
            let packet = self.inbound.read_packet()?;
            let mut r = Reader::new(&packet);
            match r.varint()? {
                login_cb::LOGIN_DISCONNECT => {
                    let json = r.string(262_144)?;
                    return Err(End::Kicked(crate::json_text::component_text(&json)));
                }
                login_cb::HELLO => self.encrypt(&mut r)?,
                login_cb::LOGIN_COMPRESSION => {
                    let threshold = r.varint()?;
                    self.inbound.set_threshold(threshold);
                    if let Ok(mut w) = self.writer.lock() {
                        w.set_threshold(threshold);
                    }
                }
                login_cb::CUSTOM_QUERY => {
                    let id = r.varint()?;
                    self.send(&p::login_custom_query_answer(id))?;
                }
                login_cb::COOKIE_REQUEST => {
                    let key = r.string(32767)?;
                    self.send(&p::login_cookie_response(&key))?;
                }
                login_cb::LOGIN_FINISHED => {
                    let (_uuid, name) = p::read_login_finished(&mut r)?;
                    self.send(&p::login_acknowledged())?;
                    self.shared.phase.store(CONFIG, Ordering::SeqCst);
                    status(format!("Joining as {name}…"));
                    return Ok(());
                }
                other => {
                    return Err(End::Error(format!("Unexpected login packet 0x{other:02x}.")));
                }
            }
        }
    }

    fn encrypt(&mut self, r: &mut Reader) -> Result<(), End> {
        let req = p::read_encryption_request(r)?;
        let secret = crypto::random_secret();
        if req.should_authenticate {
            let Profile::Online(account) = &self.profile else {
                return Err(End::Error(
                    "This server is in online mode. Sign in with a Microsoft account to join it.".into(),
                ));
            };
            status("Verifying your account…");
            let hash = crypto::server_hash(&req.server_id, &secret, &req.public_key);
            auth::join_server(&account.access_token, account.uuid, &hash).map_err(End::Error)?;
        }
        let enc_secret = crypto::rsa_encrypt(&req.public_key, &secret).map_err(End::Error)?;
        let enc_challenge = crypto::rsa_encrypt(&req.public_key, &req.challenge).map_err(End::Error)?;
        // The key packet itself is the last unencrypted one.
        {
            let mut w = self
                .writer
                .lock()
                .map_err(|_| End::Error("connection lock poisoned".into()))?;
            w.send(&p::login_key(&enc_secret, &enc_challenge))?;
            w.enable_encryption(&secret);
        }
        self.inbound.enable_encryption(&secret);
        Ok(())
    }

    fn configure(&mut self) -> Result<(), End> {
        self.send(&p::client_information(config_sb::CLIENT_INFORMATION, crate::settings().view_distance))?;
        self.send(&p::config_brand())?;
        loop {
            let packet = self.inbound.read_packet()?;
            let mut r = Reader::new(&packet);
            match r.varint()? {
                config_cb::KEEP_ALIVE => {
                    let v = r.i64()?;
                    self.send(&p::keep_alive(config_sb::KEEP_ALIVE, v))?;
                }
                config_cb::PING => {
                    let v = r.i32()?;
                    self.send(&p::pong(config_sb::PONG, v))?;
                }
                config_cb::SELECT_KNOWN_PACKS => self.send(&p::config_no_known_packs())?,
                config_cb::RESOURCE_PACK_PUSH => {
                    let (id, _) = p::read_resource_pack_push(&mut r)?;
                    self.answer_resource_pack(config_sb::RESOURCE_PACK, id)?;
                }
                config_cb::COOKIE_REQUEST => {
                    let key = r.string(32767)?;
                    self.send(&p::cookie_response(config_sb::COOKIE_RESPONSE, &key))?;
                }
                config_cb::REGISTRY_DATA => {
                    let (registry, entries) = p::read_registry(&mut r)?;
                    if registry == "minecraft:dimension_type" {
                        self.dims = entries
                            .iter()
                            .map(|(name, data)| {
                                let (min_y, height) = p::dimension_bounds(data.as_ref(), name);
                                (min_y, height, name.clone())
                            })
                            .collect();
                    }
                }
                config_cb::CODE_OF_CONDUCT => {
                    let text = r.string(1_000_000)?;
                    emit(Event::CodeOfConduct { text });
                }
                config_cb::DISCONNECT => {
                    return Err(End::Kicked(p::read_component_text(&mut r)?));
                }
                config_cb::FINISH_CONFIGURATION => {
                    self.send(&p::config_finish())?;
                    self.shared.phase.store(PLAY, Ordering::SeqCst);
                    return Ok(());
                }
                // Registries, tags, features, links, dialogs: not needed yet.
                _ => {}
            }
        }
    }

    /// We can't show resource packs yet, so we report the pack as loaded;
    /// servers that require one would otherwise kick us.
    fn answer_resource_pack(&self, id: i32, pack: u128) -> Result<(), End> {
        self.send(&p::resource_pack_status(id, pack, 3))?;
        self.send(&p::resource_pack_status(id, pack, 4))?;
        self.send(&p::resource_pack_status(id, pack, 0))
    }

    fn chat(&self, line: ChatLine) -> Result<(), End> {
        if line.signed {
            let pending = self.shared.pending_acks.fetch_add(1, Ordering::SeqCst) + 1;
            if pending >= ACK_EVERY {
                let n = self.shared.pending_acks.swap(0, Ordering::SeqCst);
                if n > 0 {
                    self.send(&p::chat_ack(n))?;
                }
            }
        }
        if !line.text.trim().is_empty() {
            emit(Event::Chat {
                text: line.text,
                kind: line.kind.to_string(),
            });
        }
        Ok(())
    }

    fn dimension(&self, index: i32, name: &str) -> (i32, i32) {
        match self.dims.get(index as usize) {
            Some(&(min_y, height, _)) => (min_y, height),
            None => p::dimension_bounds(None, name),
        }
    }

    fn play(&mut self) -> Result<(), End> {
        loop {
            let packet = self.inbound.read_packet()?;
            let mut r = Reader::new(&packet);
            let id = r.varint()?;
            match id {
                play_cb::KEEP_ALIVE => {
                    let v = r.i64()?;
                    self.send(&p::keep_alive(play_sb::KEEP_ALIVE, v))?;
                }
                play_cb::PING => {
                    let v = r.i32()?;
                    self.send(&p::pong(play_sb::PONG, v))?;
                }
                play_cb::LOGIN => {
                    let (index, name, mode) = p::read_login_dimension(&mut r)?;
                    let (min_y, height) = self.dimension(index, &name);
                    self.current_dim = name.clone();
                    match &self.game {
                        Some(game) => game.reset(min_y, height),
                        None => {
                            let game = Game::new(self.writer.clone(), min_y, height);
                            game.start();
                            crate::begin_game(game.clone());
                            self.game = Some(game);
                        }
                    }
                    if let Some(game) = &self.game {
                        game.set_mode(mode);
                        game.set_dimension(&name);
                    }
                    emit(Event::Joined {
                        server: self.host.clone(),
                        version: GAME_VERSION.to_string(),
                    });
                }
                play_cb::RESPAWN => {
                    let (index, name, mode) = p::read_respawn_dimension(&mut r)?;
                    let (min_y, height) = self.dimension(index, &name);
                    if let Some(game) = &self.game {
                        game.set_mode(mode);
                    }
                    // Same dimension (respawning after death): keep the world.
                    if name != self.current_dim {
                        if let Some(game) = &self.game {
                            game.reset(min_y, height);
                            game.set_dimension(&name);
                        }
                        self.current_dim = name;
                    }
                }
                play_cb::PLAYER_POSITION => {
                    let t = p::read_teleport(&mut r)?;
                    match &self.game {
                        Some(game) => game.teleport(&t),
                        None => self.send(&p::accept_teleportation(t.id))?,
                    }
                    if !self.loaded_sent {
                        self.loaded_sent = true;
                        self.send(&p::player_loaded())?;
                    }
                }
                play_cb::LEVEL_CHUNK_WITH_LIGHT => {
                    if let Some(game) = &self.game {
                        let count = game.world.lock().map(|w| w.section_count()).unwrap_or(24);
                        let (cx, cz, sections, light, signs, banners) = crate::world::chunk::read_chunk_packet_with_signs(&mut r, count)?;
                        game.load_chunk(cx, cz, sections, light);
                        for ((x, y, z), lines) in signs {
                            game.set_text(x, y, z, Some(lines));
                        }
                        for ((x, y, z), layers) in banners {
                            game.set_banner(x, y, z, Some(layers));
                        }
                    }
                }
                play_cb::BLOCK_ENTITY_DATA => {
                    let (x, y, z) = crate::world::chunk::unpack_block_pos(r.i64()?);
                    r.varint()?;
                    let tag = crate::proto::nbt::read_network(&mut r)?;
                    if let (Some(game), Some(lines)) = (&self.game, crate::world::chunk::sign_lines(&tag)) {
                        game.set_text(x, y, z, Some(lines));
                    }
                    if let (Some(game), Some(layers)) = (&self.game, crate::world::chunk::banner_layers(&tag)) {
                        game.set_banner(x, y, z, Some(layers));
                    }
                }
                play_cb::OPEN_SIGN_EDITOR => {
                    let (x, y, z) = crate::world::chunk::unpack_block_pos(r.i64()?);
                    let front = r.bool()?;
                    if let Some(game) = &self.game {
                        game.set_sign_side(front);
                        let lines = game.world.lock().ok().and_then(|w| w.texts.get(&(x, y, z)).cloned()).unwrap_or_default();
                        emit(Event::EditSign { x, y, z, lines: if front { lines.to_vec() } else { vec![String::new(); 4] } });
                    }
                }
                play_cb::FORGET_LEVEL_CHUNK => {
                    let packed = r.i64()?;
                    if let Some(game) = &self.game {
                        game.unload_chunk(packed as i32, (packed >> 32) as i32);
                    }
                }
                play_cb::BLOCK_UPDATE => {
                    let (x, y, z) = crate::world::chunk::unpack_block_pos(r.i64()?);
                    let state = r.varint()?;
                    if let Some(game) = &self.game {
                        game.server_block(x, y, z, state.clamp(0, u16::MAX as i32) as u16);
                    }
                }
                play_cb::SOUND | play_cb::SOUND_ENTITY => {
                    if let Some(game) = &self.game {
                        let _ = game.read_sound(&mut r, id == play_cb::SOUND_ENTITY);
                    }
                }
                play_cb::SECTION_BLOCKS_UPDATE => {
                    let (sx, sy, sz) = crate::world::chunk::unpack_section_pos(r.i64()?);
                    let n = r.varint()?;
                    if !(0..=4096).contains(&n) {
                        return Err(End::Error("Bad block update from the server.".into()));
                    }
                    for _ in 0..n {
                        let v = r.varlong()?;
                        if let Some(game) = &self.game {
                            let state = (v >> 12).clamp(0, u16::MAX as i64) as u16;
                            let x = sx * 16 + ((v >> 8) & 15) as i32;
                            let z = sz * 16 + ((v >> 4) & 15) as i32;
                            let y = sy * 16 + (v & 15) as i32;
                            game.set_block(x, y, z, state);
                        }
                    }
                }
                play_cb::SET_HEALTH => {
                    let (health, food) = p::read_health(&mut r)?;
                    emit(Event::Health { health, food });
                    if health <= 0.0 {
                        emit(Event::Died { message: "You died!".into() });
                    }
                }
                play_cb::GAME_EVENT => {
                    let event = r.u8()?;
                    let value = r.f32()?;
                    // 3: the game mode changed.
                    if event == 3 {
                        if let Some(game) = &self.game {
                            game.set_mode(value.clamp(0.0, 3.0) as u8);
                        }
                    }
                }
                play_cb::SET_HELD_SLOT => {
                    let slot = r.varint()?;
                    if let Some(game) = &self.game {
                        game.set_held(slot.clamp(0, 8) as usize);
                    }
                    emit(Event::HeldSlot { slot });
                }
                play_cb::CHUNK_BATCH_FINISHED => {
                    // How many chunks a tick we can take: plenty, meshing
                    // runs on its own thread.
                    self.send(&p::chunk_batch_received(25.0))?;
                }
                play_cb::ADD_ENTITY
                | play_cb::REMOVE_ENTITIES
                | play_cb::MOVE_ENTITY_POS
                | play_cb::MOVE_ENTITY_POS_ROT
                | play_cb::MOVE_ENTITY_ROT
                | play_cb::ENTITY_POSITION_SYNC
                | play_cb::TELEPORT_ENTITY
                | play_cb::ROTATE_HEAD => {
                    if let Some(game) = &self.game {
                        if let Ok(mut es) = game.entities.lock() {
                            let _ = match id {
                                play_cb::ADD_ENTITY => es.read_add(&mut r),
                                play_cb::REMOVE_ENTITIES => es.read_remove(&mut r),
                                play_cb::MOVE_ENTITY_POS => es.read_move(&mut r, true, false),
                                play_cb::MOVE_ENTITY_POS_ROT => es.read_move(&mut r, true, true),
                                play_cb::MOVE_ENTITY_ROT => es.read_move(&mut r, false, true),
                                play_cb::ENTITY_POSITION_SYNC => es.read_sync(&mut r),
                                play_cb::TELEPORT_ENTITY => es.read_teleport(&mut r),
                                _ => es.read_head(&mut r),
                            };
                        }
                    }
                }
                play_cb::PLAYER_INFO_UPDATE | play_cb::PLAYER_INFO_REMOVE => {
                    if let Some(game) = &self.game {
                        let changed = game
                            .players
                            .lock()
                            .map(|mut l| {
                                if id == play_cb::PLAYER_INFO_UPDATE {
                                    l.read_update(&mut r).is_ok()
                                } else {
                                    l.read_remove(&mut r).is_ok()
                                }
                            })
                            .unwrap_or(false);
                        if changed {
                            game.emit_players();
                        }
                    }
                }
                play_cb::LIGHT_UPDATE => {
                    if let Some(game) = &self.game {
                        let cx = r.varint()?;
                        let cz = r.varint()?;
                        let n = game.world.lock().map(|w| w.light_section_count()).unwrap_or(26);
                        if let Ok(light) = crate::world::chunk::read_light(&mut r, n) {
                            game.apply_light(cx, cz, light);
                        }
                    }
                }
                play_cb::SET_TIME => {
                    // The game time, then the world's clocks: the first is
                    // the day (ticks so far, part tick, ticks per tick).
                    let _game_time = r.i64()?;
                    let clocks = r.varint()?;
                    if clocks > 0 {
                        let _clock = r.varint()?;
                        let total = r.varlong()?;
                        let _partial = r.f32()?;
                        let rate = r.f32()?;
                        if let Some(game) = &self.game {
                            game.set_day_time(total, rate);
                        }
                    }
                }
                play_cb::PLAYER_ABILITIES => {
                    let flags = r.u8()?;
                    let speed = r.f32()?;
                    if let Some(game) = &self.game {
                        game.set_abilities(flags, speed);
                    }
                }
                play_cb::CONTAINER_SET_CONTENT
                | play_cb::CONTAINER_SET_DATA
                | play_cb::CONTAINER_SET_SLOT
                | play_cb::SET_CURSOR_ITEM
                | play_cb::SET_PLAYER_INVENTORY
                | play_cb::OPEN_SCREEN
                | play_cb::CONTAINER_CLOSE => {
                    if let Some(game) = &self.game {
                        let opened = id == play_cb::OPEN_SCREEN;
                        {
                            let Ok(mut inv) = game.inventory.lock() else { continue };
                            // A slot we can't read yet leaves that slot as it was.
                            let _ = match id {
                                play_cb::CONTAINER_SET_CONTENT => inv.read_content(&mut r),
                                play_cb::CONTAINER_SET_SLOT => inv.read_slot_update(&mut r),
                                play_cb::CONTAINER_SET_DATA => inv.read_data(&mut r),
                                play_cb::SET_CURSOR_ITEM => inv.read_cursor(&mut r),
                                play_cb::SET_PLAYER_INVENTORY => inv.read_player_slot(&mut r),
                                play_cb::OPEN_SCREEN => inv.read_open(&mut r),
                                _ => {
                                    inv.close();
                                    Ok(())
                                }
                            };
                        }
                        game.emit_inventory();
                        if opened {
                            emit(Event::OpenScreen {});
                        } else if id == play_cb::CONTAINER_CLOSE {
                            emit(Event::CloseScreen {});
                        }
                    }
                }
                play_cb::SYSTEM_CHAT => {
                    let line = p::read_system_chat(&mut r)?;
                    self.chat(line)?;
                }
                play_cb::PLAYER_CHAT => match p::read_player_chat(&mut r) {
                    Ok(line) => self.chat(line)?,
                    Err(e) => emit(Event::Chat {
                        text: format!("(couldn't read a chat message: {e})"),
                        kind: "system".into(),
                    }),
                },
                play_cb::DISGUISED_CHAT => {
                    let line = p::read_disguised_chat(&mut r)?;
                    self.chat(line)?;
                }
                play_cb::RESOURCE_PACK_PUSH => {
                    let (id, _) = p::read_resource_pack_push(&mut r)?;
                    self.answer_resource_pack(play_sb::RESOURCE_PACK, id)?;
                }
                play_cb::COOKIE_REQUEST => {
                    let key = r.string(32767)?;
                    self.send(&p::cookie_response(play_sb::COOKIE_RESPONSE, &key))?;
                }
                play_cb::START_CONFIGURATION => {
                    self.send(&p::configuration_acknowledged())?;
                    self.shared.phase.store(CONFIG, Ordering::SeqCst);
                    status("The server is switching worlds…");
                    self.configure()?;
                }
                play_cb::DISCONNECT => {
                    return Err(End::Kicked(p::read_component_text(&mut r)?));
                }
                _ => {}
            }
        }
    }
}
