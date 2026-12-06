//! The packets OxideMC sends, and the clientbound packets it reads, for
//! protocol 777. Field orders follow the game's packet definitions.

use super::ids::{config_sb, login_sb, play_sb, PROTOCOL};
use super::nbt::{component_text, read_network};
use super::text::strip_legacy_codes;
use super::wire::*;

// ---------------------------------------------------------------- serverbound

/// Handshake `intention`: protocol, address, port, then 2 (login).
pub fn handshake(host: &str, port: u16) -> Vec<u8> {
    let mut b = packet(0x00);
    write_varint(&mut b, PROTOCOL);
    write_string(&mut b, host);
    b.extend(port.to_be_bytes());
    write_varint(&mut b, 2);
    b
}

/// Login `hello`: the player's name and profile id.
pub fn login_hello(name: &str, uuid: u128) -> Vec<u8> {
    let mut b = packet(login_sb::HELLO);
    write_string(&mut b, name);
    b.extend(uuid.to_be_bytes());
    b
}

/// Login `key`: the shared secret and the server's challenge, each
/// encrypted with the server's public key.
pub fn login_key(encrypted_secret: &[u8], encrypted_challenge: &[u8]) -> Vec<u8> {
    let mut b = packet(login_sb::KEY);
    write_byte_array(&mut b, encrypted_secret);
    write_byte_array(&mut b, encrypted_challenge);
    b
}

/// The answer the game gives every login plugin query: "not understood".
pub fn login_custom_query_answer(transaction_id: i32) -> Vec<u8> {
    let mut b = packet(login_sb::CUSTOM_QUERY_ANSWER);
    write_varint(&mut b, transaction_id);
    write_bool(&mut b, false);
    b
}

pub fn login_acknowledged() -> Vec<u8> {
    packet(login_sb::LOGIN_ACKNOWLEDGED)
}

/// A cookie response with no cookie stored.
pub fn cookie_response(id: i32, key: &str) -> Vec<u8> {
    let mut b = packet(id);
    write_string(&mut b, key);
    write_bool(&mut b, false);
    b
}

pub fn login_cookie_response(key: &str) -> Vec<u8> {
    cookie_response(login_sb::COOKIE_RESPONSE, key)
}

/// `client_information`: language, view distance, chat shown with colours,
/// every skin layer, right hand, no text filtering, listed, all particles.
pub fn client_information(id: i32, view_distance: u8) -> Vec<u8> {
    let mut b = packet(id);
    write_string(&mut b, "en_us");
    b.push(view_distance.clamp(2, 32));
    write_varint(&mut b, 0);
    write_bool(&mut b, true);
    b.push(0x7F);
    write_varint(&mut b, 1);
    write_bool(&mut b, false);
    write_bool(&mut b, true);
    write_varint(&mut b, 0);
    b
}

/// The `minecraft:brand` plugin message, telling the server our client name.
pub fn config_brand() -> Vec<u8> {
    let mut b = packet(config_sb::CUSTOM_PAYLOAD);
    write_string(&mut b, "minecraft:brand");
    write_string(&mut b, "oxidemc");
    b
}

pub fn keep_alive(id: i32, value: i64) -> Vec<u8> {
    let mut b = packet(id);
    b.extend(value.to_be_bytes());
    b
}

pub fn pong(id: i32, value: i32) -> Vec<u8> {
    let mut b = packet(id);
    b.extend(value.to_be_bytes());
    b
}

/// `select_known_packs` with no packs, so the server sends registries in full.
pub fn config_no_known_packs() -> Vec<u8> {
    let mut b = packet(config_sb::SELECT_KNOWN_PACKS);
    write_varint(&mut b, 0);
    b
}

/// Resource pack status. 0 = loaded, 1 = declined, 3 = accepted, 4 = downloaded.
pub fn resource_pack_status(id: i32, pack: u128, status: i32) -> Vec<u8> {
    let mut b = packet(id);
    b.extend(pack.to_be_bytes());
    write_varint(&mut b, status);
    b
}

pub fn config_finish() -> Vec<u8> {
    packet(config_sb::FINISH_CONFIGURATION)
}

pub fn config_accept_code_of_conduct() -> Vec<u8> {
    packet(config_sb::ACCEPT_CODE_OF_CONDUCT)
}

pub fn accept_teleportation(teleport_id: i32) -> Vec<u8> {
    let mut b = packet(play_sb::ACCEPT_TELEPORTATION);
    write_varint(&mut b, teleport_id);
    b
}

pub fn player_loaded() -> Vec<u8> {
    packet(play_sb::PLAYER_LOADED)
}

pub fn chunk_batch_received(chunks_per_tick: f32) -> Vec<u8> {
    let mut b = packet(play_sb::CHUNK_BATCH_RECEIVED);
    b.extend(chunks_per_tick.to_bits().to_be_bytes());
    b
}

pub fn configuration_acknowledged() -> Vec<u8> {
    packet(play_sb::CONFIGURATION_ACKNOWLEDGED)
}

/// `chat_ack`: how many signed messages we've seen since the last update.
pub fn chat_ack(offset: i32) -> Vec<u8> {
    let mut b = packet(play_sb::CHAT_ACK);
    write_varint(&mut b, offset);
    b
}

/// An unsigned `chat` message. The last-seen update acknowledges nothing
/// (20-bit set, all clear) and carries checksum 0, which the server skips.
pub fn chat_message(message: &str, timestamp_ms: i64, salt: i64, seen_offset: i32) -> Vec<u8> {
    let mut b = packet(play_sb::CHAT);
    write_string(&mut b, message);
    b.extend(timestamp_ms.to_be_bytes());
    b.extend(salt.to_be_bytes());
    write_bool(&mut b, false);
    write_varint(&mut b, seen_offset);
    b.extend([0u8; 3]);
    b.push(0);
    b
}

/// An unsigned `chat_command`, without the leading slash.
pub fn chat_command(command: &str) -> Vec<u8> {
    let mut b = packet(play_sb::CHAT_COMMAND);
    write_string(&mut b, command);
    b
}

/// `move_player_pos_rot`: feet position, rotation, and flags (bit 0 on the
/// ground, bit 1 pushing against a wall).
pub fn move_player_pos_rot(x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool, wall: bool) -> Vec<u8> {
    let mut b = packet(play_sb::MOVE_PLAYER_POS_ROT);
    for v in [x, y, z] {
        b.extend(v.to_be_bytes());
    }
    b.extend(yaw.to_bits().to_be_bytes());
    b.extend(pitch.to_bits().to_be_bytes());
    b.push(u8::from(on_ground) | u8::from(wall) << 1);
    b
}

/// `player_input`: forward, backward, left, right, jump, sneak, sprint bits.
pub fn player_input(forward: bool, backward: bool, left: bool, right: bool, jump: bool, sneak: bool, sprint: bool) -> Vec<u8> {
    let mut b = packet(play_sb::PLAYER_INPUT);
    let bits = [forward, backward, left, right, jump, sneak, sprint];
    b.push(bits.iter().enumerate().fold(0u8, |f, (i, &on)| f | u8::from(on) << i));
    b
}

pub fn client_tick_end() -> Vec<u8> {
    packet(play_sb::CLIENT_TICK_END)
}

fn block_pos(b: &mut Vec<u8>, x: i32, y: i32, z: i32) {
    let packed = (i64::from(x) & 0x3FF_FFFF) << 38 | (i64::from(z) & 0x3FF_FFFF) << 12 | (i64::from(y) & 0xFFF);
    b.extend(packed.to_be_bytes());
}

/// `player_action`: 0 start breaking, 1 stop, 2 finish; the block; the face
/// (the game's direction id); a sequence number.
pub fn player_action(action: i32, x: i32, y: i32, z: i32, face: u8, sequence: i32) -> Vec<u8> {
    let mut b = packet(play_sb::PLAYER_ACTION);
    write_varint(&mut b, action);
    block_pos(&mut b, x, y, z);
    b.push(face);
    write_varint(&mut b, sequence);
    b
}

/// `use_item_on`: main hand, the block, the face, where on the face (0..1),
/// not inside the block, not on the world border, and a sequence number.
pub fn use_item_on(x: i32, y: i32, z: i32, face: u8, cursor: [f32; 3], sequence: i32) -> Vec<u8> {
    let mut b = packet(play_sb::USE_ITEM_ON);
    write_varint(&mut b, 0);
    block_pos(&mut b, x, y, z);
    write_varint(&mut b, face as i32);
    for c in cursor {
        b.extend(c.to_bits().to_be_bytes());
    }
    write_bool(&mut b, false);
    write_bool(&mut b, false);
    write_varint(&mut b, sequence);
    b
}

/// `punch`: swings the arm (no body).
/// `use_item`: using what's in the main hand on nothing (eating, armour).
pub fn use_item(sequence: i32, yaw: f32, pitch: f32) -> Vec<u8> {
    let mut b = packet(play_sb::USE_ITEM);
    write_varint(&mut b, 0);
    write_varint(&mut b, sequence);
    b.extend(yaw.to_bits().to_be_bytes());
    b.extend(pitch.to_bits().to_be_bytes());
    b
}

/// `sign_update`: the words written on a sign.
pub fn sign_update(x: i32, y: i32, z: i32, front: bool, lines: &[String]) -> Vec<u8> {
    let mut b = packet(play_sb::SIGN_UPDATE);
    block_pos(&mut b, x, y, z);
    write_bool(&mut b, front);
    for i in 0..4 {
        let line: String = lines.get(i).map(|l| l.chars().take(384).collect()).unwrap_or_default();
        write_string(&mut b, &line);
    }
    b
}

/// `client_command`: 0 respawn after dying.
pub fn client_command(action: i32) -> Vec<u8> {
    let mut b = packet(play_sb::CLIENT_COMMAND);
    write_varint(&mut b, action);
    b
}

pub fn punch() -> Vec<u8> {
    packet(play_sb::PUNCH)
}

pub fn set_carried_item(slot: i16) -> Vec<u8> {
    let mut b = packet(play_sb::SET_CARRIED_ITEM);
    b.extend(slot.to_be_bytes());
    b
}

// ---------------------------------------------------------------- clientbound

/// `player_position`: where the server puts us.
#[derive(Debug, Clone, PartialEq)]
pub struct Teleport {
    pub id: i32,
    pub pos: [f64; 3],
    pub delta: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Bits: x, y, z, yaw, pitch, dx, dy, dz, rotate delta (relative if set).
    pub relative: i32,
}

pub fn read_teleport(r: &mut Reader) -> WireResult<Teleport> {
    let id = r.varint()?;
    let pos = [r.f64()?, r.f64()?, r.f64()?];
    let delta = [r.f64()?, r.f64()?, r.f64()?];
    let yaw = r.f32()?;
    let pitch = r.f32()?;
    let relative = r.i32()?;
    Ok(Teleport { id, pos, delta, yaw, pitch, relative })
}

/// The start of `login`'s and `respawn`'s spawn info: the dimension's
/// `dimension_type` registry index and name, then (after the seed) the game
/// mode: 0 survival, 1 creative, 2 adventure, 3 spectator.
fn read_spawn_dimension(r: &mut Reader) -> WireResult<(i32, String, u8)> {
    let kind = r.varint()?;
    let name = r.string(32767)?;
    let _seed = r.i64()?;
    let mode = r.varint()?.clamp(0, 3) as u8;
    Ok((kind, name, mode))
}

/// The dimension and game mode from a play `login` packet.
pub fn read_login_dimension(r: &mut Reader) -> WireResult<(i32, String, u8)> {
    let _player_id = r.i32()?;
    let _hardcore = r.bool()?;
    let levels = r.varint()?;
    if !(0..=1024).contains(&levels) {
        return Err(WireError("bad level list".into()));
    }
    for _ in 0..levels {
        r.string(32767)?;
    }
    let _max_players = r.varint()?;
    let _chunk_radius = r.varint()?;
    let _simulation_distance = r.varint()?;
    let _reduced_debug = r.bool()?;
    let _death_screen = r.bool()?;
    let _limited_crafting = r.bool()?;
    read_spawn_dimension(r)
}

/// The dimension and game mode from a `respawn` packet.
pub fn read_respawn_dimension(r: &mut Reader) -> WireResult<(i32, String, u8)> {
    read_spawn_dimension(r)
}

/// `registry_data`: the registry's name and, for each entry in order, its
/// name and data.
pub fn read_registry(r: &mut Reader) -> WireResult<(String, Vec<(String, Option<super::nbt::Tag>)>)> {
    let registry = r.string(32767)?;
    let n = r.varint()?;
    if !(0..=100_000).contains(&n) {
        return Err(WireError("bad registry size".into()));
    }
    let mut entries = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let name = r.string(32767)?;
        let data = if r.bool()? { Some(read_network(r)?) } else { None };
        entries.push((name, data));
    }
    Ok((registry, entries))
}

/// A `dimension_type` entry's bottom and height.
pub fn dimension_bounds(data: Option<&super::nbt::Tag>, name: &str) -> (i32, i32) {
    let get = |k: &str| match data.and_then(|d| d.get(k)) {
        Some(super::nbt::Tag::Int(v)) => Some(*v),
        _ => None,
    };
    match (get("min_y"), get("height")) {
        (Some(min_y), Some(height)) if height > 0 => (min_y, height),
        _ if name.contains("overworld") => (-64, 384),
        _ => (0, 256),
    }
}

/// `set_health`: health and food.
pub fn read_health(r: &mut Reader) -> WireResult<(f32, i32)> {
    let health = r.f32()?;
    let food = r.varint()?;
    Ok((health, food))
}

/// The encryption request.
pub struct EncryptionRequest {
    pub server_id: String,
    pub public_key: Vec<u8>,
    pub challenge: Vec<u8>,
    pub should_authenticate: bool,
}

pub fn read_encryption_request(r: &mut Reader) -> WireResult<EncryptionRequest> {
    Ok(EncryptionRequest {
        server_id: r.string(20)?,
        public_key: r.byte_array()?.to_vec(),
        challenge: r.byte_array()?.to_vec(),
        should_authenticate: r.bool()?,
    })
}

/// `login_finished`: the profile the server settled on.
pub fn read_login_finished(r: &mut Reader) -> WireResult<(u128, String)> {
    let uuid = r.uuid()?;
    let name = r.string(16)?;
    Ok((uuid, name))
}

/// A text component sent as network NBT.
pub fn read_component_text(r: &mut Reader) -> WireResult<String> {
    let tag = read_network(r)?;
    Ok(strip_legacy_codes(&component_text(&tag)))
}

/// A chat message, ready to show.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatLine {
    pub text: String,
    pub kind: &'static str,
    /// Whether the message carried a signature the client should acknowledge.
    pub signed: bool,
}

/// `system_chat`: a component, then whether it belongs above the hotbar.
pub fn read_system_chat(r: &mut Reader) -> WireResult<ChatLine> {
    let text = read_component_text(r)?;
    let overlay = r.bool()?;
    Ok(ChatLine {
        text,
        kind: if overlay { "overlay" } else { "system" },
        signed: false,
    })
}

/// A `ChatTypeDecoration`: translation key, parameter list, style.
fn skip_chat_decoration(r: &mut Reader) -> WireResult<()> {
    r.string(32767)?;
    let n = r.varint()?;
    if !(0..=16).contains(&n) {
        return Err(WireError("bad chat decoration".into()));
    }
    for _ in 0..n {
        r.varint()?;
    }
    read_network(r)?;
    Ok(())
}

/// A chat type reference: a registry id plus one, or 0 and the type inline.
/// Then the sender's name and an optional target name.
fn read_bound_chat_type(r: &mut Reader) -> WireResult<(String, Option<String>)> {
    let holder = r.varint()?;
    if holder == 0 {
        skip_chat_decoration(r)?;
        skip_chat_decoration(r)?;
    }
    let name = read_component_text(r)?;
    let target = if r.bool()? {
        Some(read_component_text(r)?)
    } else {
        None
    };
    Ok((name, target))
}

fn format_player_line(name: &str, target: Option<&str>, content: &str) -> String {
    match target {
        Some(t) => format!("{name} → {t}: {content}"),
        None => format!("<{name}> {content}"),
    }
}

/// `player_chat`. We don't verify signatures; we show the content, using the
/// server's unsigned (decorated) version when it sends one.
pub fn read_player_chat(r: &mut Reader) -> WireResult<ChatLine> {
    let _global_index = r.varint()?;
    let _sender = r.uuid()?;
    let _index = r.varint()?;
    let signed = r.bool()?;
    if signed {
        r.bytes(256)?;
    }
    let content = r.string(256)?;
    let _timestamp = r.i64()?;
    let _salt = r.i64()?;
    let seen = r.varint()?;
    if !(0..=20).contains(&seen) {
        return Err(WireError("too many last-seen entries".into()));
    }
    for _ in 0..seen {
        // A cache id plus one, or 0 and a full signature.
        if r.varint()? == 0 {
            r.bytes(256)?;
        }
    }
    let unsigned = if r.bool()? {
        Some(read_component_text(r)?)
    } else {
        None
    };
    // Filter mask: 0 pass-through, 1 fully filtered, 2 partial (a bit set).
    let filter = r.varint()?;
    if filter == 2 {
        let longs = r.varint()?;
        if longs < 0 || longs as usize * 8 > r.remaining() {
            return Err(WireError("bad filter mask".into()));
        }
        r.bytes(longs as usize * 8)?;
    }
    let (name, target) = read_bound_chat_type(r)?;
    let body = unsigned.unwrap_or(content);
    let text = if filter == 1 {
        format_player_line(&name, target.as_deref(), "(filtered)")
    } else {
        format_player_line(&name, target.as_deref(), &body)
    };
    Ok(ChatLine {
        text,
        kind: "player",
        signed,
    })
}

/// `disguised_chat`: an unsigned message shown as if from a chat type.
pub fn read_disguised_chat(r: &mut Reader) -> WireResult<ChatLine> {
    let content = read_component_text(r)?;
    let (name, target) = read_bound_chat_type(r)?;
    Ok(ChatLine {
        text: format_player_line(&name, target.as_deref(), &content),
        kind: "player",
        signed: false,
    })
}

/// Resource pack push: just the pack's id and whether it's required.
pub fn read_resource_pack_push(r: &mut Reader) -> WireResult<(u128, bool)> {
    let id = r.uuid()?;
    r.string(32767)?;
    r.string(40)?;
    let required = r.bool()?;
    Ok((id, required))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nbt_string(buf: &mut Vec<u8>, s: &str) {
        buf.push(8);
        buf.extend((s.len() as u16).to_be_bytes());
        buf.extend(s.as_bytes());
    }

    #[test]
    fn handshake_layout() {
        let p = handshake("localhost", 25565);
        let mut r = Reader::new(&p);
        assert_eq!(r.varint().unwrap(), 0);
        assert_eq!(r.varint().unwrap(), 777);
        assert_eq!(r.string(255).unwrap(), "localhost");
        assert_eq!(r.u16().unwrap(), 25565);
        assert_eq!(r.varint().unwrap(), 2);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn system_chat_reads() {
        let mut buf = Vec::new();
        nbt_string(&mut buf, "§eServer restarting");
        buf.push(0);
        let line = read_system_chat(&mut Reader::new(&buf)).unwrap();
        assert_eq!(line.text, "Server restarting");
        assert_eq!(line.kind, "system");
    }

    #[test]
    fn unsigned_player_chat_reads() {
        let mut buf = Vec::new();
        write_varint(&mut buf, 0); // global index
        buf.extend(7u128.to_be_bytes()); // sender
        write_varint(&mut buf, 0); // index
        buf.push(0); // no signature
        write_string(&mut buf, "hello world");
        buf.extend(0i64.to_be_bytes());
        buf.extend(0i64.to_be_bytes());
        write_varint(&mut buf, 0); // last seen
        buf.push(0); // no unsigned content
        write_varint(&mut buf, 0); // pass-through filter
        write_varint(&mut buf, 1); // chat type id 0
        nbt_string(&mut buf, "Alex");
        buf.push(0); // no target
        let mut r = Reader::new(&buf);
        let line = read_player_chat(&mut r).unwrap();
        assert_eq!(r.remaining(), 0);
        assert_eq!(line.text, "<Alex> hello world");
        assert!(!line.signed);
    }

    #[test]
    fn signed_player_chat_with_last_seen_reads() {
        let mut buf = Vec::new();
        write_varint(&mut buf, 3);
        buf.extend(7u128.to_be_bytes());
        write_varint(&mut buf, 1);
        buf.push(1);
        buf.extend([9u8; 256]);
        write_string(&mut buf, "hi");
        buf.extend(1i64.to_be_bytes());
        buf.extend(2i64.to_be_bytes());
        write_varint(&mut buf, 2);
        write_varint(&mut buf, 5); // cached id
        write_varint(&mut buf, 0); // full signature
        buf.extend([1u8; 256]);
        buf.push(0);
        write_varint(&mut buf, 0);
        write_varint(&mut buf, 1);
        nbt_string(&mut buf, "Steve");
        buf.push(0);
        let mut r = Reader::new(&buf);
        let line = read_player_chat(&mut r).unwrap();
        assert_eq!(r.remaining(), 0);
        assert_eq!(line.text, "<Steve> hi");
        assert!(line.signed);
    }

    #[test]
    fn movement_packets() {
        let p = move_player_pos_rot(1.5, 64.0, -2.5, 90.0, 10.0, true, false);
        let mut r = Reader::new(&p);
        assert_eq!(r.varint().unwrap(), 0x1f);
        assert_eq!(r.f64().unwrap(), 1.5);
        assert_eq!(r.f64().unwrap(), 64.0);
        assert_eq!(r.f64().unwrap(), -2.5);
        assert_eq!(r.f32().unwrap(), 90.0);
        assert_eq!(r.f32().unwrap(), 10.0);
        assert_eq!(r.u8().unwrap(), 1);
        assert_eq!(r.remaining(), 0);
        let p = player_input(true, false, false, true, true, false, true);
        assert_eq!(p, vec![0x2b, 0b101_1001]);
    }

    #[test]
    fn action_packets() {
        let p = player_action(0, 1, 64, -1, 1, 7);
        let mut r = Reader::new(&p);
        assert_eq!(r.varint().unwrap(), 0x29);
        assert_eq!(r.varint().unwrap(), 0);
        let packed = r.i64().unwrap();
        assert_eq!((packed >> 38, packed << 52 >> 52, packed << 26 >> 38), (1, 64, -1));
        assert_eq!(r.u8().unwrap(), 1);
        assert_eq!(r.varint().unwrap(), 7);
        let p = use_item_on(0, 63, 0, 1, [0.5, 1.0, 0.5], 8);
        assert_eq!(p.len(), 1 + 1 + 8 + 1 + 12 + 2 + 1);
        assert_eq!(punch(), vec![0x2e]);
    }

    #[test]
    fn login_dimension() {
        let mut b = Vec::new();
        b.extend(7i32.to_be_bytes());
        b.push(0);
        write_varint(&mut b, 1);
        write_string(&mut b, "minecraft:overworld");
        for v in [20, 8, 8] {
            write_varint(&mut b, v);
        }
        b.extend([0, 1, 0]);
        write_varint(&mut b, 2);
        write_string(&mut b, "minecraft:the_nether");
        b.extend(42i64.to_be_bytes());
        write_varint(&mut b, 1);
        assert_eq!(read_login_dimension(&mut Reader::new(&b)).unwrap(), (2, "minecraft:the_nether".to_string(), 1));
        assert_eq!(dimension_bounds(None, "minecraft:the_nether"), (0, 256));
        assert_eq!(dimension_bounds(None, "minecraft:overworld"), (-64, 384));
    }

    #[test]
    fn chat_message_layout() {
        let p = chat_message("yo", 5, 6, 2);
        let mut r = Reader::new(&p);
        assert_eq!(r.varint().unwrap(), play_sb::CHAT);
        assert_eq!(r.string(256).unwrap(), "yo");
        assert_eq!(r.i64().unwrap(), 5);
        assert_eq!(r.i64().unwrap(), 6);
        assert!(!r.bool().unwrap());
        assert_eq!(r.varint().unwrap(), 2);
        assert_eq!(r.bytes(3).unwrap(), &[0, 0, 0]);
        assert_eq!(r.u8().unwrap(), 0);
        assert_eq!(r.remaining(), 0);
    }
}
