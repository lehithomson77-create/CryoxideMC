//! A running game: the world, the player, and the two background loops that
//! keep them moving (physics at 20 ticks a second) and drawable (meshes).

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::conn::Writer;
use crate::inventory::Inventory;
use crate::proto::packets as p;
use crate::world::chunk::{LightData, Section, World};
use crate::world::entity::{Entities, PlayerList};
use crate::world::interact::{break_ticks_with, look_vector, raycast, Hit};
use crate::world::mesh::{build_section, MeshData};
use crate::world::model::ModelSet;
use crate::world::player::{Input, Player};

/// How far the player can reach, in blocks.
pub const REACH: f64 = 4.5;

/// A block being broken: where, how far along (ticks), how many it needs.
#[derive(Clone, Copy, Debug)]
struct Breaking {
    hit: Hit,
    ticks: u32,
    needed: u32,
}

pub enum MeshOut {
    /// A section's new mesh (empty means remove it). `x`, `y`, `z` are the
    /// section's lowest corner in block coordinates.
    Section { x: i32, y: i32, z: i32, data: MeshData },
    /// Forget every mesh (new dimension, or disconnected).
    ClearAll,
}

pub struct Game {
    pub world: Mutex<World>,
    pub player: Mutex<Player>,
    pub input: Mutex<Input>,
    dirty: Mutex<HashSet<(i32, usize, i32)>>,
    pub meshes: Mutex<VecDeque<MeshOut>>,
    pub running: AtomicBool,
    /// The sign side the server is waiting for (front or back).
    sign_front: AtomicBool,
    /// Which dimension we're in (0 overworld, 1 Nether, 2 End), for the sky.
    dimension: std::sync::atomic::AtomicU8,
    pub last_tick: Mutex<Instant>,
    writer: Arc<Mutex<Writer>>,
    /// 0 survival, 1 creative, 2 adventure, 3 spectator.
    mode: Mutex<u8>,
    /// Counts block actions so the server can confirm them.
    sequence: Mutex<i32>,
    /// Held down: keep breaking whatever is under the crosshair.
    break_held: AtomicBool,
    /// Held down on a mob: attack again when the cooldown ends.
    attacking: AtomicBool,
    breaking: Mutex<Option<Breaking>>,
    /// Creative breaks one block per press, then waits a moment.
    break_cooldown: Mutex<u32>,
    models: Mutex<Option<Arc<ModelSet>>>,
    pub inventory: Mutex<Inventory>,
    /// Time of day (0..24000) and how fast it runs (ticks per tick).
    day_time: Mutex<(f32, f32)>,
    pub entities: Mutex<Entities>,
    pub players: Mutex<PlayerList>,
    /// Where a block was just placed against, waiting for the server to
    /// confirm it (to play the place sound).
    pending_place: Mutex<Option<((i32, i32, i32), Instant)>>,
    /// Distance walked since the last footstep.
    walked: Mutex<f64>,
    local: Mutex<Option<Arc<crate::local::LocalWorld>>>,
    /// The hotbar slot in hand (0..8).
    held: Mutex<usize>,
    /// Ticks until the next attack is allowed.
    attack_cooldown: Mutex<u32>,
}

impl Game {
    pub fn new(writer: Arc<Mutex<Writer>>, min_y: i32, height: i32) -> Arc<Game> {
        Arc::new(Game {
            sign_front: AtomicBool::new(true),
            dimension: std::sync::atomic::AtomicU8::new(0),
            world: Mutex::new(World::new(min_y, height)),
            player: Mutex::new(Player::default()),
            input: Mutex::new(Input::default()),
            dirty: Mutex::new(HashSet::new()),
            meshes: Mutex::new(VecDeque::new()),
            running: AtomicBool::new(true),
            last_tick: Mutex::new(Instant::now()),
            writer,
            mode: Mutex::new(0),
            sequence: Mutex::new(0),
            break_held: AtomicBool::new(false),
            attacking: AtomicBool::new(false),
            breaking: Mutex::new(None),
            break_cooldown: Mutex::new(0),
            models: Mutex::new(crate::assets::current_models()),
            inventory: Mutex::new(Inventory::default()),
            day_time: Mutex::new((6000.0, 0.0)),
            entities: Mutex::new(Entities::default()),
            players: Mutex::new(PlayerList::default()),
            pending_place: Mutex::new(None),
            walked: Mutex::new(0.0),
            local: Mutex::new(None),
            held: Mutex::new(0),
            attack_cooldown: Mutex::new(0),
        })
    }

    pub fn set_held(&self, slot: usize) {
        if let Ok(mut h) = self.held.lock() {
            *h = slot.min(8);
        }
    }

    pub fn held_slot(&self) -> usize {
        self.held.lock().map(|h| *h).unwrap_or(0)
    }

    /// The name of the item in hand, if any.
    pub fn held_item(&self) -> Option<String> {
        let slot = self.held_slot();
        let inv = self.inventory.lock().ok()?;
        Some(inv.player.get(36 + slot)?.as_ref()?.item_name().to_string())
    }

    /// Tells the app who's on the server.
    pub fn emit_players(&self) {
        if let Ok(list) = self.players.lock() {
            let mut players: Vec<crate::PlayerView> = list
                .players
                .values()
                .filter(|p| p.listed && !p.name.is_empty())
                .map(|p| crate::PlayerView { name: p.display.clone().unwrap_or_else(|| p.name.clone()), ping: p.latency })
                .collect();
            players.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            crate::emit(crate::Event::Players { players });
        }
    }

    /// Tells the app what's in the inventory now.
    pub fn emit_inventory(&self) {
        if let Ok(inv) = self.inventory.lock() {
            crate::emit(crate::Event::Inventory { view: inv.view() });
        }
    }

    /// A click in the open window (or the player's inventory).
    pub fn click(&self, slot: i16, button: i8, mode: i32) {
        let packet = {
            let Ok(inv) = self.inventory.lock() else { return };
            let (window, state) = inv.click_target();
            crate::proto::items::container_click(
                crate::proto::ids::play_sb::CONTAINER_CLICK,
                window,
                state,
                slot,
                button,
                mode,
                inv.carried.as_ref(),
            )
        };
        self.send(&packet);
    }

    /// Closes the open container (or the player's own inventory screen).
    pub fn close_window(&self) {
        let window = self.inventory.lock().map(|inv| inv.open.as_ref().map(|w| w.id).unwrap_or(0)).unwrap_or(0);
        // Tell the server first (singleplayer hands back what was left in
        // a crafting grid before the window goes).
        let mut b = crate::proto::wire::packet(crate::proto::ids::play_sb::CONTAINER_CLOSE);
        crate::proto::wire::write_varint(&mut b, window);
        self.send(&b);
        if let Ok(mut inv) = self.inventory.lock() {
            inv.close();
        }
        self.emit_inventory();
    }

    /// Drops the held item (one, or the whole stack).
    pub fn drop_held(&self, all: bool) {
        let seq = self.next_sequence();
        self.send(&p::player_action(if all { 3 } else { 4 }, 0, 0, 0, 0, seq));
    }

    pub fn set_mode(&self, mode: u8) {
        if let Ok(mut m) = self.mode.lock() {
            *m = mode;
        }
        if let Ok(mut pl) = self.player.lock() {
            pl.no_clip = mode == 3;
            if mode == 3 {
                pl.flying = true;
                pl.may_fly = true;
            } else if mode != 1 {
                pl.flying = false;
                pl.may_fly = false;
            }
        }
        self.emit_abilities();
    }

    pub fn mode(&self) -> u8 {
        self.mode.lock().map(|m| *m).unwrap_or(0)
    }

    /// The game's textures and models are ready: redraw everything with them.
    pub fn set_models(&self, models: Option<Arc<ModelSet>>) {
        if let Ok(mut m) = self.models.lock() {
            *m = models;
        }
        let keys: Vec<(i32, i32, usize)> = {
            let Ok(w) = self.world.lock() else { return };
            let n = w.section_count();
            w.chunks.keys().map(|&(x, z)| (x, z, n)).collect()
        };
        for (x, z, n) in keys {
            for sy in 0..n {
                self.mark(x, sy, z);
            }
        }
    }

    fn next_sequence(&self) -> i32 {
        let Ok(mut s) = self.sequence.lock() else { return 0 };
        *s = s.wrapping_add(1).max(1);
        *s
    }

    fn eye(&self) -> [f64; 3] {
        self.player.lock().map(|p| p.eye_position(1.0)).unwrap_or([0.0; 3])
    }

    /// Plays one of a block's sounds (0 break, 1 step, 2 place, 3 hit) there.
    fn block_sound(&self, state: u16, which: usize, x: i32, y: i32, z: i32, volume: f32) {
        let t = crate::sound::block_sounds(state);
        let event = [t.2, t.3, t.4, t.5][which.min(3)];
        if event.is_empty() {
            return;
        }
        let (v, pitch) = match which {
            1 => (t.0 * 0.15, t.1),
            3 => (t.0 * 0.25, t.1 * 0.5),
            _ => ((t.0 + 1.0) / 2.0, t.1 * 0.8),
        };
        crate::sound::play_at(event, v * volume, pitch, [x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5], self.eye());
    }

    /// A block change from the server.
    pub fn server_block(&self, x: i32, y: i32, z: i32, state: u16) {
        let placed = self
            .pending_place
            .lock()
            .ok()
            .and_then(|mut p| match *p {
                Some((pos, t)) if pos == (x, y, z) && t.elapsed() < Duration::from_secs(2) && state != 0 => p.take(),
                _ => None,
            })
            .is_some();
        if placed {
            self.block_sound(state, 2, x, y, z, 1.0);
        }
        self.set_block(x, y, z, state);
    }

    /// Server sounds: `sound` (at a place) and `sound_entity` (at a mob).
    pub fn read_sound(&self, r: &mut crate::proto::wire::Reader, on_entity: bool) -> crate::proto::wire::WireResult<()> {
        let holder = r.varint()?;
        let name = if holder == 0 {
            let n = r.string(32767)?;
            if r.bool()? {
                r.f32()?;
            }
            n
        } else {
            crate::proto::registries::SOUND_EVENTS.get(holder as usize - 1).copied().unwrap_or("").to_string()
        };
        let _category = r.varint()?;
        let pos = if on_entity {
            let id = r.varint()?;
            self.entities.lock().ok().and_then(|e| e.list.get(&id).map(|e| e.pos))
        } else {
            Some([r.i32()? as f64 / 8.0, r.i32()? as f64 / 8.0, r.i32()? as f64 / 8.0])
        };
        let volume = r.f32()?;
        let pitch = r.f32()?;
        if let Some(pos) = pos {
            crate::sound::play_at(&name, volume, pitch, pos, self.eye());
        }
        Ok(())
    }

    /// The block under the crosshair right now.
    pub fn target(&self) -> Option<Hit> {
        let (eye, dir) = {
            let pl = self.player.lock().ok()?;
            if !pl.placed {
                return None;
            }
            (pl.eye_position(1.0), look_vector(pl.yaw, pl.pitch))
        };
        let w = self.world.lock().ok()?;
        raycast(&w, eye, dir, REACH)
    }

    /// The entity under the crosshair (nearer than any block), if any.
    pub fn target_entity(&self) -> Option<i32> {
        let (eye, dir) = {
            let pl = self.player.lock().ok()?;
            if !pl.placed {
                return None;
            }
            (pl.eye_position(1.0), look_vector(pl.yaw, pl.pitch))
        };
        let (id, dist) = self.entities.lock().ok()?.raycast(eye, dir, 3.0, None)?;
        let block = self.target().map(|h| {
            let d = [h.point[0] - eye[0], h.point[1] - eye[1], h.point[2] - eye[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        });
        if block.map_or(true, |b| dist < b) {
            Some(id)
        } else {
            None
        }
    }

    /// Hits the entity under the crosshair. Returns true if there was one.
    fn attack_target(&self) -> bool {
        if self.mode() == 3 {
            return false;
        }
        let Some(id) = self.target_entity() else { return false };
        if let Ok(mut c) = self.attack_cooldown.lock() {
            if *c > 0 {
                return true;
            }
            *c = 10;
        }
        let mut b = crate::proto::wire::packet(crate::proto::ids::play_sb::ATTACK);
        crate::proto::wire::write_varint(&mut b, id);
        self.send(&b);
        self.send(&p::punch());
        true
    }

    /// Breaking: `true` while the finger is held down, `false` when lifted.
    pub fn hold_break(&self, held: bool) {
        if held && self.attack_target() {
            // Hitting a mob, not digging: keep hitting while held.
            self.attacking.store(true, Ordering::SeqCst);
            return;
        }
        if !held {
            self.attacking.store(false, Ordering::SeqCst);
        }
        self.break_held.store(held, Ordering::SeqCst);
        if !held {
            if let Ok(mut c) = self.break_cooldown.lock() {
                *c = 0;
            }
            if let Some(b) = self.breaking.lock().ok().and_then(|mut b| b.take()) {
                let seq = self.next_sequence();
                self.send(&p::player_action(1, b.hit.x, b.hit.y, b.hit.z, b.hit.face as u8, seq));
            }
        }
    }

    /// How far the current break is (0..1), or -1 when not breaking.
    pub fn break_progress(&self) -> f32 {
        match self.breaking.lock().ok().and_then(|b| *b) {
            Some(b) if b.needed > 0 => (b.ticks as f32 / b.needed as f32).min(1.0),
            _ => -1.0,
        }
    }

    /// A tap: use what's in the hand on the block under the crosshair (the
    /// server places the block, opens a door, and so on, and tells us).
    pub fn use_on_target(&self) {
        if self.mode() == 3 {
            return;
        }
        let Some(hit) = self.target() else {
            // Nothing there: use the item itself (eat, put armour on).
            self.use_item();
            self.send(&p::punch());
            return;
        };
        let cursor = [
            (hit.point[0] - hit.x as f64).clamp(0.0, 1.0) as f32,
            (hit.point[1] - hit.y as f64).clamp(0.0, 1.0) as f32,
            (hit.point[2] - hit.z as f64).clamp(0.0, 1.0) as f32,
        ];
        let (dx, dy, dz) = hit.face.offset();
        if let Ok(mut p) = self.pending_place.lock() {
            *p = Some(((hit.x + dx, hit.y + dy, hit.z + dz), Instant::now()));
        }
        let seq = self.next_sequence();
        self.send(&p::use_item_on(hit.x, hit.y, hit.z, hit.face as u8, cursor, seq));
        // Not a block (food, armour): the game uses it too, as on nothing.
        let not_block = self.held_item().map_or(false, |i| crate::world::block::state_of(&i, &[]).is_none());
        if not_block {
            self.use_item();
        }
        self.send(&p::punch());
    }

    fn use_item(&self) {
        if self.held_item().is_none() {
            return;
        }
        let (yaw, pitch) = self.player.lock().map(|p| (p.yaw, p.pitch)).unwrap_or_default();
        let seq = self.next_sequence();
        self.send(&p::use_item(seq, yaw, pitch));
    }

    /// The time of day now (0..24000).
    pub fn day_time(&self) -> f32 {
        self.day_time.lock().map(|d| d.0).unwrap_or(6000.0)
    }

    /// One tick of breaking.
    fn tick_breaking(&self, on_ground: bool) {
        if !self.break_held.load(Ordering::SeqCst) || self.attacking.load(Ordering::SeqCst) {
            return;
        }
        let mode = self.mode();
        if mode == 2 || mode == 3 {
            return;
        }
        if let Ok(mut c) = self.break_cooldown.lock() {
            if *c > 0 {
                *c -= 1;
                return;
            }
        }
        let target = self.target();
        let mut current = self.breaking.lock().map(|b| *b).unwrap_or(None);
        // Looking at another block now: give up the old one.
        if let Some(b) = current {
            let same = target.map(|t| (t.x, t.y, t.z) == (b.hit.x, b.hit.y, b.hit.z)).unwrap_or(false);
            if !same {
                let seq = self.next_sequence();
                self.send(&p::player_action(1, b.hit.x, b.hit.y, b.hit.z, b.hit.face as u8, seq));
                current = None;
            }
        }
        let Some(hit) = target else {
            self.store_breaking(None);
            return;
        };
        let state = self.world.lock().ok().and_then(|w| w.block(hit.x, hit.y, hit.z)).unwrap_or(0);
        if current.is_none() {
            self.send(&p::punch());
            let seq = self.next_sequence();
            self.send(&p::player_action(0, hit.x, hit.y, hit.z, hit.face as u8, seq));
            let tool = self.held_item().unwrap_or_default();
            let needed = if mode == 1 { Some(0) } else { break_ticks_with(state, on_ground, &tool) };
            match needed {
                None => {
                    self.store_breaking(Some(Breaking { hit, ticks: 0, needed: u32::MAX }));
                    return;
                }
                Some(0) => {
                    // Instant: the start packet was enough.
                    self.block_sound(state, 0, hit.x, hit.y, hit.z, 1.0);
                    self.set_block(hit.x, hit.y, hit.z, 0);
                    self.store_breaking(None);
                    if let Ok(mut c) = self.break_cooldown.lock() {
                        *c = 5;
                    }
                    return;
                }
                Some(n) => current = Some(Breaking { hit, ticks: 0, needed: n }),
            }
        }
        let Some(mut b) = current else { return };
        if b.needed == u32::MAX {
            self.store_breaking(Some(b));
            return;
        }
        b.ticks += 1;
        if b.ticks >= b.needed {
            let seq = self.next_sequence();
            self.send(&p::player_action(2, b.hit.x, b.hit.y, b.hit.z, b.hit.face as u8, seq));
            if let Some(st) = self.world.lock().ok().and_then(|w| w.block(b.hit.x, b.hit.y, b.hit.z)) {
                self.block_sound(st, 0, b.hit.x, b.hit.y, b.hit.z, 1.0);
            }
            self.set_block(b.hit.x, b.hit.y, b.hit.z, 0);
            self.store_breaking(None);
            if let Ok(mut c) = self.break_cooldown.lock() {
                *c = 5;
            }
            self.send(&p::punch());
        } else {
            if b.ticks % 5 == 0 {
                self.send(&p::punch());
            }
            if b.ticks % 4 == 1 {
                if let Some(st) = self.world.lock().ok().and_then(|w| w.block(b.hit.x, b.hit.y, b.hit.z)) {
                    self.block_sound(st, 3, b.hit.x, b.hit.y, b.hit.z, 1.0);
                }
            }
            self.store_breaking(Some(b));
        }
    }

    /// A footstep sound every so often while walking on the ground.
    fn footsteps(&self) {
        let (moved, ground, x, y, z) = {
            let Ok(pl) = self.player.lock() else { return };
            let d = ((pl.x - pl.prev.0).powi(2) + (pl.z - pl.prev.2).powi(2)).sqrt();
            (d, pl.on_ground && !pl.sneaking && !pl.in_water, pl.x, pl.y, pl.z)
        };
        if !ground {
            return;
        }
        let step = {
            let Ok(mut w) = self.walked.lock() else { return };
            *w += moved;
            if *w > 1.7 {
                *w = 0.0;
                true
            } else {
                false
            }
        };
        if step {
            let (bx, by, bz) = (x.floor() as i32, (y - 0.2).floor() as i32, z.floor() as i32);
            if let Some(st) = self.world.lock().ok().and_then(|w| w.block(bx, by, bz)).filter(|s| *s != 0) {
                self.block_sound(st, 1, bx, by, bz, 1.0);
            }
        }
    }

    fn store_breaking(&self, b: Option<Breaking>) {
        if let Ok(mut slot) = self.breaking.lock() {
            *slot = b;
        }
    }

    pub fn send(&self, packet: &[u8]) {
        let local = self.local.lock().ok().and_then(|l| l.clone());
        if let Some(world) = local {
            world.handle(self, packet);
            return;
        }
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.send(packet);
        }
    }

    /// Singleplayer: packets go to this world instead of a server.
    pub fn set_local(&self, world: Arc<crate::local::LocalWorld>) {
        if let Ok(mut l) = self.local.lock() {
            *l = Some(world);
        }
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    fn mark(&self, cx: i32, sy: usize, cz: i32) {
        if let Ok(mut d) = self.dirty.lock() {
            d.insert((cx, sy, cz));
        }
    }

    /// Marks every section of a chunk, and the sections of its neighbours
    /// whose edge faces it may now hide or show.
    fn mark_chunk_and_neighbours(&self, cx: i32, cz: i32, count: usize) {
        for sy in 0..count {
            self.mark(cx, sy, cz);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                self.mark(cx + dx, sy, cz + dz);
            }
        }
    }

    pub fn load_chunk(&self, cx: i32, cz: i32, sections: Vec<Option<Section>>, light: Option<LightData>) {
        let count;
        {
            let Ok(mut w) = self.world.lock() else { return };
            count = w.section_count();
            w.chunks.insert((cx, cz), crate::world::chunk::Chunk { sections, ..Default::default() });
            if let Some(light) = light {
                w.apply_light(cx, cz, light);
            }
        }
        self.mark_chunk_and_neighbours(cx, cz, count);
    }

    /// New light for a chunk (`light_update`): redraw it and its edges.
    pub fn apply_light(&self, cx: i32, cz: i32, light: LightData) {
        let count = {
            let Ok(mut w) = self.world.lock() else { return };
            if !w.apply_light(cx, cz, light) {
                return;
            }
            w.section_count()
        };
        self.mark_chunk_and_neighbours(cx, cz, count);
    }

    /// The time of day (0..24000, 6000 is noon).
    pub fn set_day_time(&self, t: i64, rate: f32) {
        if let Ok(mut d) = self.day_time.lock() {
            *d = (t.rem_euclid(24000) as f32, rate);
        }
    }

    /// How bright the sky is now: 1 at noon, about 0.2 at midnight.
    pub fn daylight(&self) -> f32 {
        let t = self.day_time.lock().map(|d| d.0).unwrap_or(6000.0);
        // The sun's angle: 0 at noon.
        let angle = (t / 24000.0 - 0.25) * std::f32::consts::TAU;
        (angle.cos() * 2.0 + 0.5).clamp(0.2, 1.0)
    }

    /// The server's abilities packet: flying allowed, flying now, speed.
    pub fn set_abilities(&self, flags: u8, fly_speed: f32) {
        let mode = self.mode();
        if let Ok(mut pl) = self.player.lock() {
            pl.flying = flags & 0x02 != 0 || mode == 3;
            pl.may_fly = flags & 0x04 != 0 || mode == 3;
            pl.fly_speed = if fly_speed > 0.0 { fly_speed } else { 0.05 };
            pl.no_clip = mode == 3;
        }
        self.emit_abilities();
    }

    fn emit_abilities(&self) {
        if let Ok(pl) = self.player.lock() {
            crate::emit(crate::Event::Abilities { flying: pl.flying, may_fly: pl.may_fly });
        }
    }

    /// Double-tap jump or the fly button.
    pub fn toggle_fly(&self) {
        let flying = {
            let Ok(mut pl) = self.player.lock() else { return };
            if !pl.may_fly || pl.no_clip {
                return;
            }
            pl.flying = !pl.flying;
            pl.flying
        };
        self.send_abilities(flying);
        self.emit_abilities();
    }

    fn send_abilities(&self, flying: bool) {
        let mut b = crate::proto::wire::packet(crate::proto::ids::play_sb::PLAYER_ABILITIES);
        b.push(if flying { 0x02 } else { 0 });
        self.send(&b);
    }

    pub fn unload_chunk(&self, cx: i32, cz: i32) {
        let (min_y, count) = {
            let Ok(mut w) = self.world.lock() else { return };
            w.unload(cx, cz);
            w.texts.retain(|&(x, _, z), _| (x >> 4, z >> 4) != (cx, cz));
            w.banners.retain(|&(x, _, z), _| (x >> 4, z >> 4) != (cx, cz));
            (w.min_y, w.section_count())
        };
        if let Ok(mut d) = self.dirty.lock() {
            d.retain(|&(x, _, z)| (x, z) != (cx, cz));
        }
        if let Ok(mut m) = self.meshes.lock() {
            for sy in 0..count {
                m.push_back(MeshOut::Section {
                    x: cx * 16,
                    y: min_y + sy as i32 * 16,
                    z: cz * 16,
                    data: MeshData::default(),
                });
            }
        }
    }

    pub fn set_block(&self, x: i32, y: i32, z: i32, state: u16) {
        let (min_y, ok) = {
            let Ok(mut w) = self.world.lock() else { return };
            (w.min_y, w.set_block(x, y, z, state))
        };
        if !ok {
            return;
        }
        let sy = ((y - min_y) >> 4) as usize;
        let (cx, cz) = (x >> 4, z >> 4);
        self.mark(cx, sy, cz);
        let (lx, ly, lz) = (x & 15, (y - min_y) & 15, z & 15);
        if lx == 0 {
            self.mark(cx - 1, sy, cz);
        }
        if lx == 15 {
            self.mark(cx + 1, sy, cz);
        }
        if lz == 0 {
            self.mark(cx, sy, cz - 1);
        }
        if lz == 15 {
            self.mark(cx, sy, cz + 1);
        }
        if ly == 0 && sy > 0 {
            self.mark(cx, sy - 1, cz);
        }
        if ly == 15 {
            self.mark(cx, sy + 1, cz);
        }
    }

    /// The dimension by its game name ("minecraft:the_nether"…).
    pub fn set_dimension(&self, name: &str) {
        let n = match name.trim_start_matches("minecraft:") {
            "the_nether" => 1,
            "the_end" => 2,
            _ => 0,
        };
        self.dimension.store(n, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn dimension(&self) -> u8 {
        self.dimension.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Which side of a sign the server opened the editor for.
    pub fn set_sign_side(&self, front: bool) {
        self.sign_front.store(front, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn sign_side(&self) -> bool {
        self.sign_front.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Sets (or clears) what's written on a sign, and redraws it.
    pub fn set_text(&self, x: i32, y: i32, z: i32, lines: Option<[String; 4]>) {
        let min_y = {
            let Ok(mut w) = self.world.lock() else { return };
            match lines {
                Some(l) => {
                    w.texts.insert((x, y, z), l);
                }
                None => {
                    w.texts.remove(&(x, y, z));
                }
            }
            w.min_y
        };
        self.mark(x >> 4, ((y - min_y) >> 4) as usize, z >> 4);
    }

    /// Sets (or clears) a banner's pattern layers, and redraws it.
    pub fn set_banner(&self, x: i32, y: i32, z: i32, layers: Option<Vec<(String, [u8; 3])>>) {
        let min_y = {
            let Ok(mut w) = self.world.lock() else { return };
            match layers {
                Some(l) => {
                    w.banners.insert((x, y, z), l);
                }
                None => {
                    w.banners.remove(&(x, y, z));
                }
            }
            w.min_y
        };
        self.mark(x >> 4, ((y - min_y) >> 4) as usize, z >> 4);
    }

    /// A new dimension: empty world, forget all meshes, wait to be placed.
    pub fn reset(&self, min_y: i32, height: i32) {
        if let Ok(mut w) = self.world.lock() {
            *w = World::new(min_y, height);
        }
        if let Ok(mut d) = self.dirty.lock() {
            d.clear();
        }
        if let Ok(mut m) = self.meshes.lock() {
            m.clear();
            m.push_back(MeshOut::ClearAll);
        }
        if let Ok(mut p) = self.player.lock() {
            p.placed = false;
        }
        if let Ok(mut e) = self.entities.lock() {
            e.clear();
        }
    }

    /// The server moved us: apply it, confirm it, and report where we are.
    pub fn teleport(&self, t: &p::Teleport) {
        let (x, y, z, yaw, pitch, ground) = {
            let Ok(mut pl) = self.player.lock() else { return };
            let rel = |bit: i32| t.relative & (1 << bit) != 0;
            pl.x = if rel(0) { pl.x + t.pos[0] } else { t.pos[0] };
            pl.y = if rel(1) { pl.y + t.pos[1] } else { t.pos[1] };
            pl.z = if rel(2) { pl.z + t.pos[2] } else { t.pos[2] };
            pl.yaw = if rel(3) { pl.yaw + t.yaw } else { t.yaw };
            pl.pitch = if rel(4) { pl.pitch + t.pitch } else { t.pitch };
            pl.vx = if rel(5) { pl.vx + t.delta[0] } else { t.delta[0] };
            pl.vy = if rel(6) { pl.vy + t.delta[1] } else { t.delta[1] };
            pl.vz = if rel(7) { pl.vz + t.delta[2] } else { t.delta[2] };
            pl.prev = (pl.x, pl.y, pl.z);
            pl.placed = true;
            (pl.x, pl.y, pl.z, pl.yaw, pl.pitch, pl.on_ground)
        };
        self.send(&p::accept_teleportation(t.id));
        self.send(&p::move_player_pos_rot(x, y, z, yaw, pitch, ground, false));
    }

    /// Starts the physics and mesh loops.
    pub fn start(self: &Arc<Self>) {
        let g = self.clone();
        thread::spawn(move || g.tick_loop());
        let g = self.clone();
        thread::spawn(move || g.mesh_loop());
    }

    fn tick_loop(&self) {
        let mut next = Instant::now();
        let mut last_input: Option<u8> = None;
        while self.running.load(Ordering::SeqCst) {
            next += Duration::from_millis(50);
            let input = self.input.lock().map(|i| *i).unwrap_or_default();
            let (state, landed) = {
                let (Ok(world), Ok(mut pl)) = (self.world.lock(), self.player.lock()) else { break };
                let was_flying = pl.flying;
                pl.tick(&world, input);
                let landed = was_flying && !pl.flying;
                (pl.placed.then(|| (pl.x, pl.y, pl.z, pl.yaw, pl.pitch, pl.on_ground, pl.horizontal_collision, pl.sprinting)), landed)
            };
            if let Ok(mut t) = self.last_tick.lock() {
                *t = Instant::now();
            }
            if let Some(s) = &state {
                self.tick_breaking(s.5);
            }
            if let Ok(mut d) = self.day_time.lock() {
                d.0 = (d.0 + d.1).rem_euclid(24000.0);
            }
            if let Ok(mut e) = self.entities.lock() {
                e.tick();
            }
            self.footsteps();
            if let Ok(mut c) = self.attack_cooldown.lock() {
                *c = c.saturating_sub(1);
            }
            if self.attacking.load(Ordering::SeqCst) && !self.attack_target() {
                // The mob is gone or out of reach: dig instead.
                self.attacking.store(false, Ordering::SeqCst);
            }
            if landed {
                self.send_abilities(false);
                self.emit_abilities();
            }
            if let Some((x, y, z, yaw, pitch, ground, wall, sprinting)) = state {
                let bits = [
                    input.forward > 0.3,
                    input.forward < -0.3,
                    input.strafe < -0.3,
                    input.strafe > 0.3,
                    input.jump,
                    input.sneak,
                    sprinting,
                ];
                let packed = bits.iter().enumerate().fold(0u8, |f, (i, &on)| f | u8::from(on) << i);
                if last_input != Some(packed) {
                    last_input = Some(packed);
                    self.send(&p::player_input(bits[0], bits[1], bits[2], bits[3], bits[4], bits[5], bits[6]));
                }
                self.send(&p::move_player_pos_rot(x, y, z, yaw, pitch, ground, wall));
                self.send(&p::client_tick_end());
            }
            let now = Instant::now();
            if next > now {
                thread::sleep(next - now);
            } else {
                next = now;
            }
        }
    }

    fn mesh_loop(&self) {
        while self.running.load(Ordering::SeqCst) {
            let (pcx, pcz) = self
                .player
                .lock()
                .map(|p| ((p.x.floor() as i32) >> 4, (p.z.floor() as i32) >> 4))
                .unwrap_or((0, 0));
            let batch: Vec<(i32, usize, i32)> = {
                let Ok(mut d) = self.dirty.lock() else { break };
                if d.is_empty() {
                    Vec::new()
                } else {
                    let mut all: Vec<_> = d.iter().copied().collect();
                    all.sort_by_key(|&(x, _, z)| (x - pcx).abs().max((z - pcz).abs()));
                    all.truncate(24);
                    for k in &all {
                        d.remove(k);
                    }
                    all
                }
            };
            if batch.is_empty() {
                thread::sleep(Duration::from_millis(8));
                continue;
            }
            let models = self.models.lock().ok().and_then(|m| m.clone());
            for (cx, sy, cz) in batch {
                let out = {
                    let Ok(w) = self.world.lock() else { return };
                    if !w.chunks.contains_key(&(cx, cz)) || sy >= w.section_count() {
                        continue;
                    }
                    MeshOut::Section {
                        x: cx * 16,
                        y: w.min_y + sy as i32 * 16,
                        z: cz * 16,
                        data: build_section(&w, cx, sy, cz, models.as_deref()),
                    }
                };
                if let Ok(mut m) = self.meshes.lock() {
                    m.push_back(out);
                }
            }
        }
    }

    /// How far we are between the last tick and the next (0..1).
    pub fn partial_tick(&self) -> f64 {
        self.last_tick
            .lock()
            .map(|t| t.elapsed().as_secs_f64() / 0.05)
            .unwrap_or(1.0)
            .min(1.0)
    }
}
