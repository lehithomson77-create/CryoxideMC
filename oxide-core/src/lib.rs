//! OxideMC's engine. The iOS app talks to it through C functions:
//! `oxide_send` takes a JSON command, `oxide_poll` returns the next JSON
//! event (or NULL), `oxide_free` frees an event string, and
//! `oxide_version` returns the game version the engine speaks. While in a
//! world, `oxide_next_mesh` / `oxide_free_mesh` hand over section meshes,
//! `oxide_camera` gives the camera, and `oxide_input` / `oxide_look` /
//! `oxide_select_slot` take touch controls.

use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::{Deserialize, Serialize};

mod assets;
mod auth;
mod conn;
mod crafting;
mod crypto;
mod game;
mod inventory;
mod json_text;
mod local;
pub mod proto;
mod session;
mod social;
mod friends;
mod loot;
mod skins;
mod structures;
mod survival;
mod worldgen;
mod sound;
pub mod world;

/// Something for the app to show.
#[derive(Serialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    AuthCode { user_code: String, verification_uri: String },
    AuthOk { name: String, uuid: String, refresh_token: String },
    AuthError { message: String },
    Status { text: String },
    Joined { server: String, version: String },
    Chat { text: String, kind: String },
    CodeOfConduct { text: String },
    Disconnected { reason: String },
    Health { health: f32, food: i32 },
    /// The player died: show the death screen.
    Died { message: String },
    /// The OxideMC friends list (None: unchanged). `message`: something to
    /// tell the player; `error`: something went wrong.
    OxideFriends {
        friends: Option<Vec<friends::OxideFriend>>,
        requests: Option<Vec<friends::FriendRequest>>,
        invites: Option<Vec<friends::Invite>>,
        message: Option<String>,
        error: Option<String>,
    },
    /// Pictures of the loom's patterns: (pattern, RGBA 20×40, base64).
    LoomIcons { icons: Vec<(String, String)> },
    /// How changing the player's skin went.
    SkinResult { ok: bool, message: String },
    /// Write on the sign just placed (or tapped).
    EditSign { x: i32, y: i32, z: i32, lines: Vec<String> },
    HeldSlot { slot: i32 },
    /// What's in the inventory and any open container.
    Inventory {
        #[serde(flatten)]
        view: inventory::InventoryView,
    },
    /// The server opened a container: show the inventory screen.
    OpenScreen {},
    /// The server closed it.
    CloseScreen {},
    /// Play a sound file (WAV) at a volume (0..1) and pitch (rate).
    Sound { path: String, volume: f32, pitch: f32 },
    /// The server's player list: names and pings.
    Players { players: Vec<PlayerView> },
    /// The player's face (8×8 RGBA, base64).
    Head { rgba: String },
    /// Xbox friends, or why they couldn't be loaded.
    Friends { friends: Vec<social::Friend>, error: Option<String> },
    /// A server list ping's answer.
    ServerStatus {
        #[serde(flatten)]
        status: social::ServerStatus,
    },
    /// Saved singleplayer worlds.
    Worlds { worlds: Vec<WorldInfo> },
    /// Flying allowed / on (creative and spectator).
    Abilities { flying: bool, may_fly: bool },
    /// The game's textures: "downloading", "loading", "ready" or "error".
    Assets { state: String, progress: f32, message: String },
}

#[derive(Serialize, Debug)]
pub struct PlayerView {
    pub name: String,
    pub ping: i32,
}

#[derive(Serialize, Debug)]
pub struct WorldInfo {
    pub name: String,
    pub seed: String,
    pub survival: bool,
}

/// Something the app asks for.
#[derive(Deserialize, Debug)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Command {
    SignIn {
        client_id: String,
        refresh_token: Option<String>,
    },
    /// Finish a sign-in from the Microsoft login page (login.live.com).
    SignInCode {
        code: String,
    },
    SignOut,
    Connect {
        host: String,
        port: u16,
        offline_name: Option<String>,
    },
    Chat {
        text: String,
    },
    AcceptCodeOfConduct,
    Disconnect,
    /// A click in the inventory screen: `mode` 0 click (button 0 left, 1
    /// right), 1 shift-click, 2 swap with hotbar `button`, 4 drop.
    Click {
        slot: i16,
        button: i8,
        mode: i32,
    },
    CloseWindow,
    /// Come back after dying.
    Respawn,
    /// A new skin for the signed-in player: PNG (base64), and whether it
    /// has slim arms.
    UploadSkin {
        png: String,
        #[serde(default)]
        slim: bool,
    },
    /// Back to the default skin.
    ResetSkin,
    /// The OxideMC friends service's address (empty: off).
    SetFriendsService {
        url: String,
    },
    /// Whether friends can see (and join) the server the player is on.
    FriendsShare {
        share: bool,
    },
    RefreshOxideFriends,
    /// Ask someone (by Minecraft name) to be friends.
    OxideFriendRequest {
        name: String,
    },
    OxideFriendAccept {
        uuid: String,
    },
    OxideFriendDecline {
        uuid: String,
    },
    OxideFriendRemove {
        uuid: String,
    },
    /// Invite a friend to the server the player is on.
    InviteFriend {
        uuid: String,
    },
    /// Done with an invite (joined or dismissed).
    ClearInvite {
        id: String,
    },
    /// The pattern picked in a loom.
    LoomPick {
        pattern: String,
    },
    /// The words for a sign.
    SignText {
        x: i32,
        y: i32,
        z: i32,
        lines: Vec<String>,
    },
    /// Open (or create) a singleplayer world.
    Singleplayer {
        name: String,
        seed: Option<String>,
        #[serde(default)]
        survival: bool,
    },
    ListWorlds,
    RefreshFriends,
    AddFriend {
        gamertag: String,
    },
    RemoveFriend {
        xuid: String,
    },
    PingServer {
        address: String,
        host: String,
        port: u16,
    },
    DeleteWorld {
        name: String,
    },
    /// Opening the player's own inventory (nothing to tell the server).
    OpenInventory,
    Drop {
        all: bool,
    },
    /// Field of view (degrees) and how many chunks to ask the server for.
    Settings {
        fov: f32,
        view_distance: u8,
    },
    /// Where OxideMC keeps downloaded game files (the app's own folder).
    SetDataDir {
        path: String,
        /// Where saved worlds go (the Files app can see it, and backups
        /// include it). Worlds in the old place are moved there.
        #[serde(default)]
        worlds: Option<String>,
    },
}

/// Player settings the engine needs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    pub fov: f32,
    pub view_distance: u8,
}

static SETTINGS: Mutex<Settings> = Mutex::new(Settings { fov: 70.0, view_distance: 8 });

pub(crate) fn settings() -> Settings {
    SETTINGS.lock().map(|s| *s).unwrap_or(Settings { fov: 70.0, view_distance: 8 })
}

static EVENTS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static ACCOUNT: Mutex<Option<auth::Account>> = Mutex::new(None);

/// The signed-in account (player name, UUID, Minecraft access token), for the new
/// engine, which joins servers with it. None when signed out.
pub fn account_session() -> Option<(String, u128, String)> {
    let account = ACCOUNT.lock().ok()?;
    account
        .as_ref()
        .map(|a| (a.name.clone(), a.uuid, a.access_token.clone()))
}
static CONNECTION: Mutex<Option<(u64, session::Handle)>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static GAME: Mutex<Option<Arc<game::Game>>> = Mutex::new(None);

pub(crate) fn begin_game(g: Arc<game::Game>) {
    if let Ok(mut slot) = GAME.lock() {
        *slot = Some(g);
    }
}

/// Clears the running game if it is still `g` (a newer one may have started).
pub(crate) fn end_game(g: &Arc<game::Game>) {
    if let Ok(mut slot) = GAME.lock() {
        if slot.as_ref().map_or(false, |cur| Arc::ptr_eq(cur, g)) {
            *slot = None;
            if let Ok(mut m) = g.meshes.lock() {
                m.clear();
            }
            PENDING_CLEAR.store(true, Ordering::SeqCst);
        }
    }
}

/// Set when the app should forget all meshes on its next `oxide_next_mesh`.
static PENDING_CLEAR: AtomicBool = AtomicBool::new(false);

fn current_game() -> Option<Arc<game::Game>> {
    GAME.lock().ok().and_then(|g| g.clone())
}

pub(crate) fn emit(event: Event) {
    if let Ok(json) = serde_json::to_string(&event) {
        if let Ok(mut q) = EVENTS.lock() {
            q.push_back(json);
            // Don't grow without bound if the app stops polling.
            while q.len() > 5000 {
                q.pop_front();
            }
        }
    }
}

fn disconnect_current() {
    friends::set_presence("menu", None);
    local::stop();
    if let Ok(mut c) = CONNECTION.lock() {
        if let Some((_, handle)) = c.take() {
            handle.disconnect();
        }
    }
}

fn xbl_token() -> Option<String> {
    let token = ACCOUNT.lock().ok().and_then(|a| a.as_ref().map(|a| a.xbl_token.clone())).filter(|t| !t.is_empty());
    if token.is_none() {
        emit(Event::Friends { friends: Vec::new(), error: Some("Sign in with Microsoft to see your friends.".into()) });
    }
    token
}

fn refresh_friends() {
    let Some(token) = xbl_token() else { return };
    match social::friends(&token) {
        Ok(friends) => emit(Event::Friends { friends, error: None }),
        Err(e) => emit(Event::Friends { friends: Vec::new(), error: Some(e) }),
    }
}

fn finish_sign_in(result: Result<auth::Account, String>) {
    match result {
        Ok(account) => {
            emit(Event::AuthOk {
                name: account.name.clone(),
                uuid: proto::wire::uuid_to_string(account.uuid),
                refresh_token: account.refresh_token.clone(),
            });
            let skin = account.skin_url.clone();
            if let Ok(mut a) = ACCOUNT.lock() {
                *a = Some(account);
            }
            friends::signed_in_changed();
            // Signed in: the player owns the game, so fetch its textures.
            assets::ensure(true);
            // Their face, for the launcher.
            if let Some(url) = skin {
                thread::spawn(move || {
                    if let Some(px) = social::head(&url) {
                        emit(Event::Head { rgba: social::base64(&px) });
                    }
                });
            }
        }
        Err(message) => emit(Event::AuthError { message }),
    }
}

fn handle(command: Command) {
    match command {
        Command::SignIn {
            client_id,
            refresh_token,
        } => {
            thread::spawn(move || finish_sign_in(auth::sign_in(&client_id, refresh_token.as_deref())));
        }
        Command::SignInCode { code } => {
            thread::spawn(move || finish_sign_in(auth::sign_in_with_code(&code)));
        }
        Command::SignOut => {
            if let Ok(mut a) = ACCOUNT.lock() {
                *a = None;
            }
            friends::signed_in_changed();
        }
        Command::Connect {
            host,
            port,
            offline_name,
        } => {
            disconnect_current();
            let profile = match offline_name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                Some(name) => session::Profile::Offline { name },
                None => match ACCOUNT.lock().ok().and_then(|a| a.clone()) {
                    Some(account) => session::Profile::Online(account),
                    None => {
                        emit(Event::Disconnected {
                            reason: "Sign in with Microsoft, or pick an offline name, first.".into(),
                        });
                        return;
                    }
                },
            };
            let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
            friends::set_presence("server", Some(if port == 25565 { host.clone() } else { format!("{host}:{port}") }));
            thread::spawn(move || {
                session::run(host, port, profile, |h| {
                    if let Ok(mut c) = CONNECTION.lock() {
                        *c = Some((generation, h));
                    }
                });
                if let Ok(mut c) = CONNECTION.lock() {
                    if matches!(&*c, Some((g, _)) if *g == generation) {
                        *c = None;
                        friends::set_presence("menu", None);
                    }
                }
            });
        }
        Command::Chat { text } => {
            if let Ok(c) = CONNECTION.lock() {
                if let Some((_, h)) = &*c {
                    h.send_chat(&text);
                }
            }
        }
        Command::AcceptCodeOfConduct => {
            if let Ok(c) = CONNECTION.lock() {
                if let Some((_, h)) = &*c {
                    h.accept_code_of_conduct();
                }
            }
        }
        Command::Disconnect => disconnect_current(),
        Command::Click { slot, button, mode } => {
            if let Some(g) = current_game() {
                g.click(slot, button, mode);
            }
        }
        Command::Singleplayer { name, seed, survival } => {
            disconnect_current();
            // A number, or any text turned into one (as the game does).
            let seed = seed.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).map(|s| {
                s.parse::<i64>().map(|n| n as u64).unwrap_or_else(|_| {
                    s.bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64))
                })
            });
            friends::set_presence("singleplayer", None);
            thread::spawn(move || local::start(name, seed, survival));
        }
        Command::RefreshFriends => {
            thread::spawn(refresh_friends);
        }
        Command::AddFriend { gamertag } => {
            thread::spawn(move || {
                let Some(token) = xbl_token() else { return };
                if let Err(e) = social::add_friend(&token, &gamertag) {
                    emit(Event::Friends { friends: Vec::new(), error: Some(e) });
                    return;
                }
                refresh_friends();
            });
        }
        Command::RemoveFriend { xuid } => {
            thread::spawn(move || {
                let Some(token) = xbl_token() else { return };
                if let Err(e) = social::remove_friend(&token, &xuid) {
                    emit(Event::Friends { friends: Vec::new(), error: Some(e) });
                    return;
                }
                refresh_friends();
            });
        }
        Command::PingServer { address, host, port } => {
            thread::spawn(move || emit(Event::ServerStatus { status: social::ping(&address, &host, port) }));
        }
        Command::ListWorlds => {
            let worlds = local::list().into_iter().map(|(name, seed, survival)| WorldInfo { name, seed: (seed as i64).to_string(), survival }).collect();
            emit(Event::Worlds { worlds });
        }
        Command::DeleteWorld { name } => {
            local::delete(&name);
            let worlds = local::list().into_iter().map(|(name, seed, survival)| WorldInfo { name, seed: (seed as i64).to_string(), survival }).collect();
            emit(Event::Worlds { worlds });
        }
        Command::CloseWindow => {
            if let Some(g) = current_game() {
                g.close_window();
            }
        }
        Command::LoomPick { pattern } => local::loom_pick(pattern),
        Command::SignText { x, y, z, lines } => {
            if local::is_running() {
                local::sign_text(x, y, z, lines);
            } else if let Some(g) = current_game() {
                g.send(&proto::packets::sign_update(x, y, z, g.sign_side(), &lines));
            }
        }
        Command::SetFriendsService { url } => friends::configure(url),
        Command::FriendsShare { share } => friends::set_share(share),
        Command::RefreshOxideFriends => friends::act("/state", serde_json::json!({})),
        Command::OxideFriendRequest { name } => friends::act("/friends/request", serde_json::json!({ "name": name })),
        Command::OxideFriendAccept { uuid } => friends::act("/friends/accept", serde_json::json!({ "uuid": uuid })),
        Command::OxideFriendDecline { uuid } => friends::act("/friends/decline", serde_json::json!({ "uuid": uuid })),
        Command::OxideFriendRemove { uuid } => friends::act("/friends/remove", serde_json::json!({ "uuid": uuid })),
        Command::InviteFriend { uuid } => friends::invite(uuid),
        Command::ClearInvite { id } => friends::act("/invites/clear", serde_json::json!({ "id": id })),
        Command::UploadSkin { png, slim } => {
            let token = ACCOUNT.lock().ok().and_then(|a| a.as_ref().map(|a| a.access_token.clone())).unwrap_or_default();
            thread::spawn(move || {
                let result = skins::upload(&token, &png, slim);
                if result.is_ok() {
                    if let Some(face) = skins::decode_base64(&png).and_then(|d| skins::face(&d)) {
                        emit(Event::Head { rgba: social::base64(&face) });
                    }
                }
                let (ok, message) = match result {
                    Ok(()) => (true, "Your new skin is on. Other players see it when you next join a server.".to_string()),
                    Err(e) => (false, e),
                };
                emit(Event::SkinResult { ok, message });
            });
        }
        Command::ResetSkin => {
            let token = ACCOUNT.lock().ok().and_then(|a| a.as_ref().map(|a| a.access_token.clone())).unwrap_or_default();
            thread::spawn(move || {
                let (ok, message) = match skins::reset(&token) {
                    Ok(()) => (true, "Back to the default skin.".to_string()),
                    Err(e) => (false, e),
                };
                emit(Event::SkinResult { ok, message });
            });
        }
        Command::Respawn => {
            if let Some(g) = current_game() {
                g.send(&proto::packets::client_command(0));
            }
        }
        Command::OpenInventory => {
            if let Some(g) = current_game() {
                g.emit_inventory();
            }
        }
        Command::Drop { all } => {
            if let Some(g) = current_game() {
                g.drop_held(all);
            }
        }
        Command::Settings { fov, view_distance } => {
            if let Ok(mut s) = SETTINGS.lock() {
                s.fov = fov.clamp(30.0, 110.0);
                s.view_distance = view_distance.clamp(2, 32);
            }
        }
        Command::SetDataDir { path, worlds } => {
            assets::set_data_dir(path.into());
            if let Some(w) = worlds {
                local::set_worlds_dir(w.into());
            }
            // Already downloaded on an earlier sign-in: load it now.
            assets::ensure(false);
        }
    }
}

/// Runs a JSON command. Safe to call from any thread.
///
/// # Safety
/// `json` must be NULL or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn oxide_send(json: *const c_char) {
    if json.is_null() {
        return;
    }
    let text = CStr::from_ptr(json).to_string_lossy().into_owned();
    let _ = catch_unwind(AssertUnwindSafe(|| match serde_json::from_str::<Command>(&text) {
        Ok(cmd) => handle(cmd),
        Err(e) => emit(Event::Status {
            text: format!("Bad command from the app: {e}"),
        }),
    }));
}

/// The next event as JSON, or NULL when there is none. Free it with
/// `oxide_free`.
#[no_mangle]
pub extern "C" fn oxide_poll() -> *mut c_char {
    let next = EVENTS.lock().ok().and_then(|mut q| q.pop_front());
    match next.and_then(|s| CString::new(s).ok()) {
        Some(c) => c.into_raw(),
        None => std::ptr::null_mut(),
    }
}

/// Frees a string from `oxide_poll` or `oxide_version`.
///
/// # Safety
/// `s` must be NULL or a pointer returned by this library, freed once.
#[no_mangle]
pub unsafe extern "C" fn oxide_free(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

/// One section's mesh, handed to the app. `clear_all` set means "forget every
/// mesh" and nothing else is filled in. A mesh with no indices means "remove
/// this section". Free every mesh with `oxide_free_mesh(handle)`.
#[repr(C)]
pub struct OxideMesh {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub clear_all: i32,
    pub vertex_count: u32,
    pub index_count: u32,
    pub opaque_index_count: u32,
    pub vertices: *const u8,
    pub indices: *const u32,
    pub handle: u64,
}

/// Takes the next mesh. Returns 1 and fills `out`, or 0 when there is none.
///
/// # Safety
/// `out` must point to a writable `OxideMesh`.
#[no_mangle]
pub unsafe extern "C" fn oxide_next_mesh(out: *mut OxideMesh) -> i32 {
    if out.is_null() {
        return 0;
    }
    let empty = OxideMesh {
        x: 0,
        y: 0,
        z: 0,
        clear_all: 0,
        vertex_count: 0,
        index_count: 0,
        opaque_index_count: 0,
        vertices: std::ptr::null(),
        indices: std::ptr::null(),
        handle: 0,
    };
    if PENDING_CLEAR.swap(false, Ordering::SeqCst) {
        *out = OxideMesh { clear_all: 1, ..empty };
        return 1;
    }
    let Some(g) = current_game() else { return 0 };
    let next = g.meshes.lock().ok().and_then(|mut m| m.pop_front());
    match next {
        None => 0,
        Some(game::MeshOut::ClearAll) => {
            *out = OxideMesh { clear_all: 1, ..empty };
            1
        }
        Some(game::MeshOut::Section { x, y, z, data }) => {
            let boxed = Box::new(data);
            let m = OxideMesh {
                x,
                y,
                z,
                clear_all: 0,
                vertex_count: boxed.vertices.len() as u32,
                index_count: boxed.indices.len() as u32,
                opaque_index_count: boxed.opaque_index_count,
                vertices: boxed.vertices.as_ptr() as *const u8,
                indices: boxed.indices.as_ptr(),
                handle: 0,
            };
            let handle = Box::into_raw(boxed) as u64;
            *out = OxideMesh { handle, ..m };
            1
        }
    }
}

/// Frees a mesh from `oxide_next_mesh`.
///
/// # Safety
/// `handle` must come from `oxide_next_mesh` and be freed once (0 is ignored).
#[no_mangle]
pub unsafe extern "C" fn oxide_free_mesh(handle: u64) {
    if handle != 0 {
        drop(Box::from_raw(handle as *mut world::mesh::MeshData));
    }
}

/// The camera for this frame: a column-major view-projection matrix (16
/// floats, drawn relative to the eye) and the eye position (3 doubles).
/// Returns 1 when in a world and placed, else 0.
///
/// # Safety
/// `matrix` must hold 16 floats and `eye` 3 doubles.
#[no_mangle]
pub unsafe extern "C" fn oxide_camera(aspect: f32, matrix: *mut f32, eye: *mut f64) -> i32 {
    if matrix.is_null() || eye.is_null() {
        return 0;
    }
    let Some(g) = current_game() else { return 0 };
    let partial = g.partial_tick();
    let Ok(p) = g.player.lock() else { return 0 };
    if !p.placed {
        return 0;
    }
    let m = world::player::view_projection(p.yaw, p.pitch, settings().fov, aspect.max(0.1), 0.05, 512.0);
    std::ptr::copy_nonoverlapping(m.as_ptr(), matrix, 16);
    let e = p.eye_position(partial);
    std::ptr::copy_nonoverlapping(e.as_ptr(), eye, 3);
    1
}

/// Name tags for the players in view: a JSON list of {x, y, name} with x and
/// y across the screen (0..1, y down). Free it with `oxide_free`; NULL when
/// there are none.
#[no_mangle]
pub extern "C" fn oxide_name_tags(aspect: f32) -> *mut c_char {
    let Some(g) = current_game() else { return std::ptr::null_mut() };
    let partial = g.partial_tick();
    let Some((eye, m)) = g.player.lock().ok().filter(|p| p.placed).map(|p| {
        (p.eye_position(partial), world::player::view_projection(p.yaw, p.pitch, settings().fov, aspect.max(0.1), 0.05, 512.0))
    }) else {
        return std::ptr::null_mut();
    };
    let (Ok(es), Ok(list)) = (g.entities.lock(), g.players.lock()) else { return std::ptr::null_mut() };
    let mut tags = Vec::new();
    for e in es.list.values() {
        if e.name() != "player" {
            continue;
        }
        let Some(name) = list.players.get(&e.uuid).map(|p| p.display.clone().unwrap_or_else(|| p.name.clone())) else { continue };
        let p = e.shown(partial);
        let (x, y, z) = ((p[0] - eye[0]) as f32, (p[1] + 2.1 - eye[1]) as f32, (p[2] - eye[2]) as f32);
        if x * x + y * y + z * z > 64.0 * 64.0 {
            continue;
        }
        let w = m[3] * x + m[7] * y + m[11] * z + m[15];
        if w <= 0.05 {
            continue;
        }
        let cx = (m[0] * x + m[4] * y + m[8] * z + m[12]) / w;
        let cy = (m[1] * x + m[5] * y + m[9] * z + m[13]) / w;
        if cx.abs() > 1.2 || cy.abs() > 1.2 {
            continue;
        }
        tags.push(serde_json::json!({"x": (cx + 1.0) / 2.0, "y": (1.0 - cy) / 2.0, "name": name}));
    }
    if tags.is_empty() {
        return std::ptr::null_mut();
    }
    CString::new(serde_json::Value::Array(tags).to_string()).map(|c| c.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Movement from the touch controls. `forward` and `strafe` are -1..1
/// (forward and right positive); the flags are 0 or 1.
#[no_mangle]
pub extern "C" fn oxide_input(forward: f32, strafe: f32, jump: i32, sneak: i32, sprint: i32) {
    if let Some(g) = current_game() {
        if let Ok(mut i) = g.input.lock() {
            *i = world::player::Input {
                forward: forward.clamp(-1.0, 1.0),
                strafe: strafe.clamp(-1.0, 1.0),
                jump: jump != 0,
                sneak: sneak != 0,
                sprint: sprint != 0,
            };
        }
    }
}

/// Turns the camera by degrees (positive pitch looks down).
#[no_mangle]
pub extern "C" fn oxide_look(dyaw: f32, dpitch: f32) {
    if let Some(g) = current_game() {
        if let Ok(mut p) = g.player.lock() {
            p.look(dyaw, dpitch);
        }
    }
}

/// Selects a hotbar slot (0..8).
#[no_mangle]
pub extern "C" fn oxide_select_slot(slot: i32) {
    if let Some(g) = current_game() {
        g.set_held(slot.clamp(0, 8) as usize);
        g.send(&proto::packets::set_carried_item(slot.clamp(0, 8) as i16));
    }
}

/// Hands over the block texture atlas (RGBA) if it changed since `known`.
/// Returns its version, or 0 when there is none, and fills `width`,
/// `height` and `pixels` only when it is newer than `known`. The pixels stay
/// valid until the next call.
///
/// # Safety
/// The out pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn oxide_atlas(known: u64, width: *mut u32, height: *mut u32, pixels: *mut *const u8) -> u64 {
    static LENT: Mutex<Option<Arc<assets::Atlas>>> = Mutex::new(None);
    let (version, atlas) = assets::atlas();
    if version == 0 || version == known {
        return version;
    }
    let Some(atlas) = atlas else { return 0 };
    if width.is_null() || height.is_null() || pixels.is_null() {
        return 0;
    }
    *width = atlas.width;
    *height = atlas.height;
    *pixels = atlas.pixels.as_ptr();
    if let Ok(mut l) = LENT.lock() {
        *l = Some(atlas);
    }
    version
}

/// The item icon atlas (RGBA, 32×32 icons in item-id order, `columns`
/// per row), or NULL before the game's files are loaded. Valid until the
/// next call. Its version is the block atlas's.
///
/// # Safety
/// The out pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn oxide_item_atlas(width: *mut u32, height: *mut u32, columns: *mut u32) -> *const u8 {
    static LENT: Mutex<Option<Arc<assets::ItemAtlas>>> = Mutex::new(None);
    let Some(a) = assets::item_atlas() else { return std::ptr::null() };
    if width.is_null() || height.is_null() || columns.is_null() {
        return std::ptr::null();
    }
    *width = a.width;
    *height = a.height;
    *columns = a.columns;
    let ptr = a.pixels.as_ptr();
    if let Ok(mut l) = LENT.lock() {
        *l = Some(a);
    }
    ptr
}

/// Hands: 1 finger down to break (hold), 2 finger lifted, 3 tap to use or
/// place.
#[no_mangle]
pub extern "C" fn oxide_action(kind: i32) {
    if let Some(g) = current_game() {
        match kind {
            1 => g.hold_break(true),
            2 => g.hold_break(false),
            3 => g.use_on_target(),
            5 => g.toggle_fly(),
            _ => {}
        }
    }
}

/// Box meshes for the mobs, players and items around, as plain triangles
/// (24-byte vertices like the world's), relative to the eye. Returns the
/// vertex count and points `vertices` at them (valid until the next call).
///
/// # Safety
/// `vertices` must be valid.
#[no_mangle]
pub unsafe extern "C" fn oxide_entity_mesh(vertices: *mut *const u8) -> u32 {
    static BUF: Mutex<Vec<world::mesh::Vertex>> = Mutex::new(Vec::new());
    let Some(g) = current_game() else { return 0 };
    let partial = g.partial_tick();
    let Some(eye) = g.player.lock().ok().filter(|p| p.placed).map(|p| p.eye_position(partial)) else { return 0 };
    let (Ok(mut buf), Ok(world), Ok(es), Ok(list)) = (BUF.lock(), g.world.lock(), g.entities.lock(), g.players.lock()) else { return 0 };
    let models = assets::current_models();
    let skin = |uuid: u128| skins::model(uuid, list.players.get(&uuid).and_then(|p| p.textures.as_deref()));
    es.mesh(&world, eye, partial, models.as_deref(), &skin, &mut buf);
    if vertices.is_null() || buf.is_empty() {
        return 0;
    }
    *vertices = buf.as_ptr() as *const u8;
    buf.len() as u32
}

/// How bright the sky is now (about 0.2 at night to 1 at noon).
#[no_mangle]
pub extern "C" fn oxide_dimension() -> i32 {
    current_game().map(|g| g.dimension() as i32).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn oxide_daylight() -> f32 {
    current_game().map(|g| g.daylight()).unwrap_or(1.0)
}

/// How far the block being broken is (0..1), or -1 when not breaking.
#[no_mangle]
pub extern "C" fn oxide_break_progress() -> f32 {
    current_game().map(|g| g.break_progress()).unwrap_or(-1.0)
}

/// Whether the crosshair is on a block (1) or not (0); the block's
/// coordinates go into `pos`.
///
/// # Safety
/// `pos` must point to 3 writable i32s (or be NULL).
#[no_mangle]
pub unsafe extern "C" fn oxide_target(pos: *mut i32) -> i32 {
    let Some(hit) = current_game().and_then(|g| g.target()) else { return 0 };
    if !pos.is_null() {
        *pos = hit.x;
        *pos.add(1) = hit.y;
        *pos.add(2) = hit.z;
    }
    1
}

/// The Minecraft: Java Edition version this engine speaks, e.g. "26.3".
#[no_mangle]
pub extern "C" fn oxide_version() -> *mut c_char {
    CString::new(proto::ids::GAME_VERSION)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse() {
        let c: Command = serde_json::from_str(r#"{"cmd":"connect","host":"a.b","port":25565,"offline_name":"Steve"}"#).unwrap();
        assert!(matches!(c, Command::Connect { port: 25565, .. }));
        let c: Command = serde_json::from_str(r#"{"cmd":"chat","text":"hi"}"#).unwrap();
        assert!(matches!(c, Command::Chat { .. }));
        let c: Command = serde_json::from_str(r#"{"cmd":"sign_in_code","code":"M.C1_abc"}"#).unwrap();
        assert!(matches!(c, Command::SignInCode { .. }));
        let c: Command = serde_json::from_str(r#"{"cmd":"sign_in","client_id":"x"}"#).unwrap();
        assert!(matches!(c, Command::SignIn { refresh_token: None, .. }));
    }

    #[test]
    fn events_serialize_with_type_tag() {
        let s = serde_json::to_string(&Event::Chat {
            text: "hi".into(),
            kind: "system".into(),
        })
        .unwrap();
        assert_eq!(s, r#"{"type":"chat","text":"hi","kind":"system"}"#);
    }
}
