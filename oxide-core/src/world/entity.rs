//! Other things in the world: mobs, players, dropped items, arrows, boats…
//! Tracked from the server's packets and drawn as simple boxes coloured by
//! kind (a body, and a head for creatures that have one).

use std::collections::HashMap;

use super::chunk::World;
use super::mesh::Vertex;
use crate::proto::registries::ENTITY_TYPES;
use crate::proto::wire::{Reader, WireError, WireResult};

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: i32,
    pub uuid: u128,
    pub kind: u16,
    /// Where the server says it is.
    pub target: [f64; 3],
    /// Where we draw it (eases towards `target`), and last tick's.
    pub pos: [f64; 3],
    pub prev: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub head_yaw: f32,
    /// Walking animation: distance swung and how hard.
    pub swing: f32,
    pub amount: f32,
}

impl Entity {
    pub fn name(&self) -> &'static str {
        ENTITY_TYPES.get(self.kind as usize).copied().unwrap_or("")
    }

    /// Hit box width and height.
    pub fn size(&self) -> (f64, f64) {
        size_of(self.name())
    }

    pub fn shown(&self, partial: f64) -> [f64; 3] {
        let t = partial.clamp(0.0, 1.0);
        [
            self.prev[0] + (self.pos[0] - self.prev[0]) * t,
            self.prev[1] + (self.pos[1] - self.prev[1]) * t,
            self.prev[2] + (self.pos[2] - self.prev[2]) * t,
        ]
    }
}

/// The game's hit box sizes (width, height) for the common kinds.
pub fn size_of(name: &str) -> (f64, f64) {
    match name {
        "player" | "blaze" => (0.6, 1.8),
        "zombie" | "husk" | "drowned" | "zombie_villager" | "villager" | "witch" | "pillager" | "vindicator" | "evoker"
        | "illusioner" | "piglin" | "piglin_brute" | "zombified_piglin" | "wandering_trader" => (0.6, 1.95),
        "skeleton" | "stray" | "bogged" => (0.6, 1.99),
        "wither_skeleton" => (0.7, 2.4),
        "creeper" => (0.6, 1.7),
        "enderman" => (0.6, 2.9),
        "warden" => (0.9, 2.9),
        "spider" => (1.4, 0.9),
        "cave_spider" => (0.7, 0.5),
        "cow" | "mooshroom" => (0.9, 1.4),
        "pig" => (0.9, 0.9),
        "sheep" | "goat" => (0.9, 1.3),
        "chicken" => (0.4, 0.7),
        "horse" | "donkey" | "mule" | "skeleton_horse" | "zombie_horse" => (1.3965, 1.6),
        "llama" | "trader_llama" => (0.9, 1.87),
        "camel" => (1.7, 2.375),
        "wolf" => (0.6, 0.85),
        "cat" | "ocelot" | "fox" => (0.6, 0.7),
        "rabbit" => (0.4, 0.5),
        "bee" => (0.7, 0.6),
        "bat" => (0.5, 0.9),
        "parrot" => (0.5, 0.9),
        "squid" | "glow_squid" => (0.8, 0.8),
        "dolphin" => (0.9, 0.6),
        "turtle" => (1.2, 0.4),
        "axolotl" => (0.75, 0.42),
        "frog" => (0.5, 0.5),
        "panda" => (1.3, 1.25),
        "polar_bear" => (1.4, 1.4),
        "iron_golem" => (1.4, 2.7),
        "snow_golem" => (0.7, 1.9),
        "armor_stand" => (0.5, 1.975),
        "phantom" => (0.9, 0.5),
        "ghast" => (4.0, 4.0),
        "guardian" => (0.85, 0.85),
        "elder_guardian" => (1.9975, 1.9975),
        "slime" | "magma_cube" => (1.04, 1.04),
        "silverfish" | "endermite" => (0.4, 0.3),
        "sniffer" => (1.9, 1.75),
        "hoglin" | "zoglin" => (1.3965, 1.4),
        "strider" => (0.9, 1.7),
        "allay" | "vex" => (0.35, 0.6),
        "breeze" => (0.6, 1.77),
        "armadillo" => (0.7, 0.65),
        "ender_dragon" => (16.0, 8.0),
        "wither" => (0.9, 3.5),
        "item" => (0.25, 0.25),
        "experience_orb" => (0.5, 0.5),
        "arrow" | "spectral_arrow" | "trident" | "snowball" | "egg" | "ender_pearl" | "fireball" | "small_fireball" => {
            (0.4, 0.4)
        }
        "falling_block" | "tnt" => (0.98, 0.98),
        "end_crystal" => (2.0, 2.0),
        "minecart" | "chest_minecart" | "hopper_minecart" | "tnt_minecart" | "furnace_minecart" => (0.98, 0.7),
        n if n.ends_with("_boat") || n.ends_with("_raft") => (1.375, 0.5625),
        n if n.ends_with("display") || n == "marker" || n == "interaction" || n == "area_effect_cloud" => (0.0, 0.0),
        _ => (0.6, 1.8),
    }
}

/// A body colour that says what it is at a glance.
fn colour_of(name: &str) -> ([u8; 3], [u8; 3]) {
    // (body, head)
    match name {
        "player" => ([60, 90, 190], [200, 150, 120]),
        "zombie" | "zombie_villager" => ([40, 120, 130], [90, 150, 70]),
        "husk" => ([150, 130, 90], [170, 150, 100]),
        "drowned" => ([60, 140, 140], [80, 160, 150]),
        "skeleton" | "stray" | "bogged" => ([200, 200, 200], [225, 225, 225]),
        "wither_skeleton" => ([40, 40, 40], [55, 55, 55]),
        "creeper" => ([70, 170, 60], [80, 190, 70]),
        "enderman" => ([20, 20, 25], [30, 25, 40]),
        "spider" | "cave_spider" => ([50, 40, 35], [80, 20, 20]),
        "cow" => ([90, 60, 40], [230, 230, 230]),
        "mooshroom" => ([170, 30, 30], [230, 230, 230]),
        "pig" => ([240, 160, 160], [245, 175, 175]),
        "sheep" => ([235, 235, 235], [200, 180, 160]),
        "chicken" => ([245, 245, 245], [230, 40, 40]),
        "villager" | "wandering_trader" => ([110, 80, 50], [190, 140, 110]),
        "iron_golem" => ([200, 195, 185], [200, 195, 185]),
        "wolf" => ([215, 210, 205], [215, 210, 205]),
        "fox" => ([220, 120, 40], [230, 140, 60]),
        "item" => ([230, 200, 60], [230, 200, 60]),
        "end_crystal" => ([220, 120, 230], [250, 200, 255]),
        "ender_dragon" => ([25, 20, 30], [60, 20, 70]),
        "small_fireball" => ([250, 140, 30], [250, 160, 40]),
        "experience_orb" => ([140, 230, 60], [140, 230, 60]),
        "slime" => ([90, 190, 80], [90, 190, 80]),
        "magma_cube" => ([120, 40, 20], [200, 90, 20]),
        "blaze" => ([240, 190, 50], [250, 210, 80]),
        "ghast" => ([240, 240, 240], [240, 240, 240]),
        "tnt" => ([210, 50, 40], [210, 50, 40]),
        n if n.ends_with("_boat") || n.ends_with("_raft") => ([150, 110, 60], [150, 110, 60]),
        n if n.contains("minecart") => ([110, 110, 115], [110, 110, 115]),
        n => {
            let h = n.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
            let c = [(h >> 16) as u8 / 2 + 80, (h >> 8) as u8 / 2 + 80, h as u8 / 2 + 80];
            (c, c)
        }
    }
}

/// Creatures drawn with a head on top.
fn has_head(name: &str) -> bool {
    !matches!(
        name,
        "item" | "experience_orb" | "slime" | "magma_cube" | "tnt" | "falling_block" | "arrow" | "spectral_arrow" | "trident"
            | "snowball" | "egg" | "ender_pearl" | "fireball" | "small_fireball" | "ghast" | "squid" | "glow_squid"
            | "guardian" | "elder_guardian" | "armor_stand" | "shulker" | "phantom" | "bat" | "experience_bottle"
    ) && !name.contains("minecart")
        && !name.ends_with("_boat")
        && !name.ends_with("_raft")
        && !name.ends_with("display")
}

fn angle(r: &mut Reader) -> WireResult<f32> {
    Ok(r.u8()? as i8 as f32 * 360.0 / 256.0)
}

fn vec3(r: &mut Reader) -> WireResult<[f64; 3]> {
    Ok([r.f64()?, r.f64()?, r.f64()?])
}

/// The game's packed low-precision vector (used for velocities).
pub fn lp_vec3(r: &mut Reader) -> WireResult<[f64; 3]> {
    let lowest = r.u8()?;
    if lowest == 0 {
        return Ok([0.0; 3]);
    }
    let middle = r.u8()?;
    let highest = r.bytes(4)?;
    let highest = u32::from_be_bytes([highest[0], highest[1], highest[2], highest[3]]);
    let buffer = (u64::from(highest) << 16) | (u64::from(middle) << 8) | u64::from(lowest);
    let mut scale = u64::from(lowest & 3);
    if lowest & 4 != 0 {
        scale |= (r.varint()? as u32 as u64) << 2;
    }
    let unpack = |v: u64| ((v & 0x7FFF).min(32766) as f64 * 2.0 / 32766.0 - 1.0) * scale as f64;
    Ok([unpack(buffer >> 3), unpack(buffer >> 18), unpack(buffer >> 33)])
}

/// Someone on the server's player list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerEntry {
    pub name: String,
    /// The `textures` property (base64 JSON with the skin's address).
    pub textures: Option<String>,
    pub display: Option<String>,
    pub game_mode: i32,
    pub latency: i32,
    pub listed: bool,
}

/// The server's player list (`player_info_update` / `_remove`).
#[derive(Default, Debug)]
pub struct PlayerList {
    pub players: HashMap<u128, PlayerEntry>,
}

impl PlayerList {
    pub fn read_update(&mut self, r: &mut Reader) -> WireResult<()> {
        let actions = r.u8()?;
        let bit = |n: u8| actions & (1 << n) != 0;
        let n = r.varint()?;
        if n < 0 || n as usize > r.remaining() {
            return Err(WireError("bad player list".into()));
        }
        for _ in 0..n {
            let id = r.uuid()?;
            let mut e = self.players.get(&id).cloned().unwrap_or_default();
            if bit(0) {
                e.name = r.string(16)?;
                let props = r.varint()?;
                for _ in 0..props.clamp(0, 16) {
                    let key = r.string(64)?;
                    let value = r.string(32767)?;
                    if r.bool()? {
                        r.string(1024)?;
                    }
                    if key == "textures" {
                        e.textures = Some(value);
                    }
                }
            }
            if bit(1) && r.bool()? {
                r.uuid()?;
                r.i64()?;
                r.byte_array()?;
                r.byte_array()?;
            }
            if bit(2) {
                e.game_mode = r.varint()?;
            }
            if bit(3) {
                e.listed = r.bool()?;
            }
            if bit(4) {
                e.latency = r.varint()?;
            }
            if bit(5) {
                e.display = if r.bool()? {
                    Some(crate::proto::nbt::component_text(&crate::proto::nbt::read_network(r)?))
                } else {
                    None
                };
            }
            if bit(6) {
                r.varint()?;
            }
            if bit(7) {
                r.bool()?;
            }
            self.players.insert(id, e);
        }
        Ok(())
    }

    pub fn read_remove(&mut self, r: &mut Reader) -> WireResult<()> {
        let n = r.varint()?;
        for _ in 0..n.clamp(0, 10_000) {
            let id = r.uuid()?;
            self.players.remove(&id);
        }
        Ok(())
    }

    pub fn name(&self, uuid: u128) -> Option<&str> {
        self.players.get(&uuid).map(|p| p.name.as_str())
    }
}

/// Every entity the server has told us about.
#[derive(Default)]
pub struct Entities {
    pub list: HashMap<i32, Entity>,
}

impl Entities {
    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// `add_entity`.
    pub fn read_add(&mut self, r: &mut Reader) -> WireResult<()> {
        let id = r.varint()?;
        let uuid = r.uuid()?;
        let kind = r.varint()?;
        let pos = vec3(r)?;
        let _velocity = lp_vec3(r)?;
        let pitch = angle(r)?;
        let yaw = angle(r)?;
        let head_yaw = angle(r)?;
        let _data = r.varint()?;
        if kind < 0 || kind as usize >= ENTITY_TYPES.len() {
            return Err(WireError("unknown entity type".into()));
        }
        self.list.insert(id, Entity { id, uuid, kind: kind as u16, target: pos, pos, prev: pos, yaw, pitch, head_yaw, swing: 0.0, amount: 0.0 });
        Ok(())
    }

    /// `remove_entities`.
    pub fn read_remove(&mut self, r: &mut Reader) -> WireResult<()> {
        let n = r.varint()?;
        for _ in 0..n.clamp(0, 10_000) {
            let id = r.varint()?;
            self.list.remove(&id);
        }
        Ok(())
    }

    /// `move_entity_pos`, `move_entity_pos_rot` and `move_entity_rot`.
    pub fn read_move(&mut self, r: &mut Reader, pos: bool, rot: bool) -> WireResult<()> {
        let id = r.varint()?;
        let mut delta = [0.0f64; 3];
        if pos {
            let properties = r.varint()?;
            let steps = (properties >> 1).clamp(0, 64);
            let mut read_delta = |r: &mut Reader| -> WireResult<()> {
                for d in delta.iter_mut() {
                    *d += r.i16()? as f64 / 4096.0;
                }
                Ok(())
            };
            if steps == 0 {
                read_delta(r)?;
            } else {
                for _ in 0..steps {
                    r.varint()?;
                    read_delta(r)?;
                }
            }
        } else {
            r.bool()?;
        }
        let rotation = if rot { Some((angle(r)?, angle(r)?)) } else { None };
        if let Some(e) = self.list.get_mut(&id) {
            for (t, d) in e.target.iter_mut().zip(delta) {
                *t += d;
            }
            if let Some((yaw, pitch)) = rotation {
                e.yaw = yaw;
                e.pitch = pitch;
            }
        }
        Ok(())
    }

    /// `entity_position_sync`.
    pub fn read_sync(&mut self, r: &mut Reader) -> WireResult<()> {
        let id = r.varint()?;
        let pos = match r.varint()? {
            1 => {
                let n = r.varint()?.clamp(0, 64);
                let mut last = None;
                for _ in 0..n {
                    last = Some(vec3(r)?);
                    r.varint()?;
                }
                last
            }
            _ => Some(vec3(r)?),
        };
        let yaw = r.f32()?;
        let pitch = r.f32()?;
        if let (Some(e), Some(p)) = (self.list.get_mut(&id), pos) {
            e.target = p;
            e.yaw = yaw;
            e.pitch = pitch;
        }
        Ok(())
    }

    /// `teleport_entity`: jumps straight there (relative bits as in
    /// `player_position`).
    pub fn read_teleport(&mut self, r: &mut Reader) -> WireResult<()> {
        let id = r.varint()?;
        let pos = vec3(r)?;
        let _delta = vec3(r)?;
        let yaw = r.f32()?;
        let pitch = r.f32()?;
        let rel = r.i32()?;
        if let Some(e) = self.list.get_mut(&id) {
            for i in 0..3 {
                e.target[i] = if rel & (1 << i) != 0 { e.target[i] + pos[i] } else { pos[i] };
            }
            e.pos = e.target;
            e.prev = e.target;
            e.yaw = if rel & 8 != 0 { e.yaw + yaw } else { yaw };
            e.pitch = if rel & 16 != 0 { e.pitch + pitch } else { pitch };
        }
        Ok(())
    }

    /// `rotate_head`.
    pub fn read_head(&mut self, r: &mut Reader) -> WireResult<()> {
        let id = r.varint()?;
        let yaw = angle(r)?;
        if let Some(e) = self.list.get_mut(&id) {
            e.head_yaw = yaw;
        }
        Ok(())
    }

    /// One game tick: ease every entity a third of the way to where the
    /// server put it (as the game does), keeping last tick's spot for
    /// smooth drawing.
    pub fn tick(&mut self) {
        for e in self.list.values_mut() {
            e.prev = e.pos;
            for i in 0..3 {
                let gap = e.target[i] - e.pos[i];
                e.pos[i] = if gap.abs() > 8.0 { e.target[i] } else { e.pos[i] + gap / 3.0 };
            }
            let moved = ((e.pos[0] - e.prev[0]).powi(2) + (e.pos[2] - e.prev[2]).powi(2)).sqrt() as f32;
            e.amount += ((moved * 4.0).min(1.0) - e.amount) * 0.4;
            e.swing += e.amount;
        }
    }

    /// The nearest entity the ray hits within `reach`, and how far.
    pub fn raycast(&self, eye: [f64; 3], dir: [f64; 3], reach: f64, skip: Option<i32>) -> Option<(i32, f64)> {
        let mut best: Option<(i32, f64)> = None;
        for e in self.list.values() {
            if Some(e.id) == skip {
                continue;
            }
            let (w, h) = e.size();
            if w <= 0.0 || matches!(e.name(), "item" | "experience_orb" | "arrow" | "spectral_arrow") {
                continue;
            }
            let half = w / 2.0 + 0.1;
            let min = [e.pos[0] - half, e.pos[1] - 0.1, e.pos[2] - half];
            let max = [e.pos[0] + half, e.pos[1] + h + 0.1, e.pos[2] + half];
            if let Some(t) = ray_box(eye, dir, min, max) {
                if t <= reach && best.map_or(true, |(_, b)| t < b) {
                    best = Some((e.id, t));
                }
            }
        }
        best
    }

    /// Box meshes for every entity near the camera, positions relative to
    /// the eye.
    /// `skin`: a player's own model (their skin), by UUID, if it's ready.
    pub fn mesh(
        &self,
        world: &World,
        eye: [f64; 3],
        partial: f64,
        models: Option<&super::model::ModelSet>,
        skin: &dyn Fn(u128) -> Option<std::sync::Arc<super::mobs::MobModel>>,
        out: &mut Vec<Vertex>,
    ) {
        out.clear();
        for e in self.list.values() {
            let (w, h) = e.size();
            if w <= 0.0 {
                continue;
            }
            let p = e.shown(partial);
            let rel = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
            if rel[0].abs() > 128.0 || rel[2].abs() > 128.0 {
                continue;
            }
            let name = e.name();
            let (sky, block) = world.light(p[0].floor() as i32, (p[1] + 0.5).floor() as i32, p[2].floor() as i32);
            let light = [sky, block, 0, 0];
            // A proper model with the mob's own texture (or the player's
            // skin), when we have one.
            let own = if name == "player" { skin(e.uuid) } else { None };
            let model = own.or_else(|| models.and_then(|m| m.mobs.get(name).cloned()));
            if let (Some(set), Some(model)) = (models, model.as_ref()) {
                let pose = super::mobs::Pose {
                    body_yaw: e.yaw,
                    head_yaw: e.head_yaw,
                    pitch: e.pitch,
                    swing: e.swing,
                    amount: e.amount.min(1.0),
                };
                super::mobs::mesh(model, &pose, rel, 1.0, light, &set.atlas, out);
                continue;
            }
            let (body_c, head_c) = colour_of(name);
            let item_like = matches!(name, "item" | "experience_orb");
            if has_head(name) && h > 0.5 {
                // A creature: a body, and a head turned the way it looks.
                let head = (w.min(h) * 0.55).clamp(0.25, 0.6);
                let tall = h > w * 1.2;
                let (body_w, body_d, body_h) = if tall { (w, w * 0.6, h - head) } else { (w, h * 1.1, h * 0.75) };
                push_box(out, rel, [0.0, 0.0, 0.0], [body_w, body_h, body_d], e.yaw, body_c, light);
                let head_off = if tall { [0.0, body_h, 0.0] } else { [0.0, h - head, body_d / 2.0 + head * 0.3] };
                push_box(out, rel, head_off, [head, head, head], if tall { e.head_yaw } else { e.yaw }, head_c, light);
            } else {
                let s = if item_like { 0.25 } else { w };
                let lift = if item_like { 0.1 } else { 0.0 };
                push_box(out, rel, [0.0, lift, 0.0], [s, if item_like { s } else { h }, s], e.yaw, body_c, light);
            }
        }
    }
}

/// Adds a box (`size` width, height, depth) whose bottom centre sits at
/// `base + offset` (offset turned by `yaw`), turned by `yaw` degrees.
fn push_box(out: &mut Vec<Vertex>, base: [f64; 3], offset: [f64; 3], size: [f64; 3], yaw: f32, c: [u8; 3], light: [u8; 4]) {
    let (s, co) = (yaw as f64).to_radians().sin_cos();
    let turn = |x: f64, z: f64| (x * co - z * s, x * s + z * co);
    let (ox, oz) = turn(offset[0], offset[2]);
    let (hx, hz) = (size[0] / 2.0, size[2] / 2.0);
    let corner = |x: f64, y: f64, z: f64| -> [f32; 3] {
        let (tx, tz) = turn(x, z);
        [(base[0] + ox + tx) as f32, (base[1] + offset[1] + y) as f32, (base[2] + oz + tz) as f32]
    };
    let (y0, y1) = (0.0, size[1]);
    // Each face: four corners (outside-facing order) and its shade.
    let faces: [([[f64; 3]; 4], f32); 6] = [
        ([[-hx, y1, -hz], [hx, y1, -hz], [hx, y1, hz], [-hx, y1, hz]], 1.0),
        ([[-hx, y0, hz], [hx, y0, hz], [hx, y0, -hz], [-hx, y0, -hz]], 0.5),
        ([[hx, y1, -hz], [-hx, y1, -hz], [-hx, y0, -hz], [hx, y0, -hz]], 0.8),
        ([[-hx, y1, hz], [hx, y1, hz], [hx, y0, hz], [-hx, y0, hz]], 0.8),
        ([[-hx, y1, -hz], [-hx, y1, hz], [-hx, y0, hz], [-hx, y0, -hz]], 0.6),
        ([[hx, y1, hz], [hx, y1, -hz], [hx, y0, -hz], [hx, y0, hz]], 0.6),
    ];
    for (corners, shade) in faces {
        let colour = [(c[0] as f32 * shade) as u8, (c[1] as f32 * shade) as u8, (c[2] as f32 * shade) as u8, 255];
        let v: Vec<Vertex> = corners
            .iter()
            .map(|p| Vertex { pos: corner(p[0], p[1], p[2]), uv: [1, 1], color: colour, light })
            .collect();
        // Two triangles, as plain triangles (no index buffer).
        for i in [0, 1, 2, 0, 2, 3] {
            out.push(v[i]);
        }
    }
}

fn ray_box(o: [f64; 3], d: [f64; 3], min: [f64; 3], max: [f64; 3]) -> Option<f64> {
    let mut near = f64::NEG_INFINITY;
    let mut far = f64::INFINITY;
    for a in 0..3 {
        if d[a].abs() < 1e-12 {
            if o[a] < min[a] || o[a] > max[a] {
                return None;
            }
            continue;
        }
        let (mut t1, mut t2) = ((min[a] - o[a]) / d[a], (max[a] - o[a]) / d[a]);
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        near = near.max(t1);
        far = far.min(t2);
        if near > far {
            return None;
        }
    }
    if far < 0.0 {
        None
    } else {
        Some(near.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::wire::write_varint;

    fn add_packet(id: i32, kind: &str, pos: [f64; 3]) -> Vec<u8> {
        let mut b = Vec::new();
        write_varint(&mut b, id);
        b.extend([0u8; 16]);
        write_varint(&mut b, ENTITY_TYPES.iter().position(|n| *n == kind).unwrap() as i32);
        for c in pos {
            b.extend(c.to_be_bytes());
        }
        b.push(0); // no velocity
        b.extend([0, 64, 0]); // pitch 0, yaw 90°, head 0
        write_varint(&mut b, 0);
        b
    }

    #[test]
    fn add_move_and_remove() {
        let mut es = Entities::default();
        es.read_add(&mut Reader::new(&add_packet(7, "cow", [1.0, 64.0, 2.0]))).unwrap();
        let cow = &es.list[&7];
        assert_eq!((cow.name(), cow.yaw), ("cow", 90.0));
        let mut b = Vec::new();
        write_varint(&mut b, 7);
        write_varint(&mut b, 1); // on ground, no steps
        b.extend(4096i16.to_be_bytes());
        b.extend(0i16.to_be_bytes());
        b.extend((-2048i16).to_be_bytes());
        es.read_move(&mut Reader::new(&b), true, false).unwrap();
        assert_eq!(es.list[&7].target, [2.0, 64.0, 1.5]);
        for _ in 0..30 {
            es.tick();
        }
        assert!((es.list[&7].pos[0] - 2.0).abs() < 1e-3);
        let mut b = Vec::new();
        write_varint(&mut b, 1);
        write_varint(&mut b, 7);
        es.read_remove(&mut Reader::new(&b)).unwrap();
        assert!(es.list.is_empty());
    }

    #[test]
    fn ray_hits_a_mob_and_mesh_has_boxes() {
        let mut es = Entities::default();
        es.read_add(&mut Reader::new(&add_packet(1, "zombie", [0.5, 64.0, 3.0]))).unwrap();
        let hit = es.raycast([0.5, 65.6, 0.5], [0.0, 0.0, 1.0], 3.0, None).unwrap();
        assert_eq!(hit.0, 1);
        assert!(es.raycast([0.5, 65.6, 0.5], [0.0, 0.0, -1.0], 3.0, None).is_none());
        let mut out = Vec::new();
        es.mesh(&World::new(0, 256), [0.5, 65.6, 0.5], 1.0, None, &|_| None, &mut out);
        assert_eq!(out.len(), 72); // body and head, 36 vertices each
    }

    #[test]
    fn player_list_names() {
        let mut list = PlayerList::default();
        let mut b = vec![0b0001_1001u8]; // add, listed, latency
        write_varint(&mut b, 1);
        b.extend(7u128.to_be_bytes());
        crate::proto::wire::write_string(&mut b, "Steve");
        write_varint(&mut b, 0);
        b.push(1);
        write_varint(&mut b, 42);
        list.read_update(&mut Reader::new(&b)).unwrap();
        let p = &list.players[&7];
        assert_eq!((p.name.as_str(), p.listed, p.latency), ("Steve", true, 42));
        let mut b = Vec::new();
        write_varint(&mut b, 1);
        b.extend(7u128.to_be_bytes());
        list.read_remove(&mut Reader::new(&b)).unwrap();
        assert!(list.players.is_empty());
    }

    #[test]
    fn low_precision_vectors() {
        assert_eq!(lp_vec3(&mut Reader::new(&[0])).unwrap(), [0.0; 3]);
        // scale 1, x = +1 (32766), y = 0 (16383), z = -1 (0).
        let buffer: u64 = 1 | 32766 << 3 | 16383 << 18;
        let bytes = [(buffer & 0xFF) as u8, (buffer >> 8 & 0xFF) as u8];
        let hi = ((buffer >> 16) as u32).to_be_bytes();
        let all = [bytes[0], bytes[1], hi[0], hi[1], hi[2], hi[3]];
        let v = lp_vec3(&mut Reader::new(&all)).unwrap();
        assert!((v[0] - 1.0).abs() < 1e-3 && v[1].abs() < 1e-3 && (v[2] + 1.0).abs() < 1e-3);
    }
}
