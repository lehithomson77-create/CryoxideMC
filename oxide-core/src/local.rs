//! Singleplayer: a world on the device with no server. The game runs as
//! usual; the packets it would send are answered here instead. Terrain
//! comes from the seed, and every block the player changes is saved.
//!
//! Creative worlds: fly, break instantly, build from a full inventory.
//! Survival worlds: mine (with the right tool for drops), place what you
//! have, craft with the game's own recipes, and watch out for mobs at night
//! and long falls.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::game::Game;
use crate::inventory::Window;
use crate::proto::ids::play_sb;
use crate::proto::items::ItemStack;
use crate::proto::registries::{ENTITY_TYPES, ITEMS};
use crate::proto::wire::Reader;
use crate::sound;
use crate::world::block::{block_of, shape, state_of, Shape};
use crate::world::entity::Entity;
use crate::world::interact::harvestable;
use crate::world::model::Dir;
use crate::world::player::{Input, Player};
use crate::world::{light, terrain};
use crate::{emit, Event};

const START_ITEMS: &[&str] = &[
    "grass_block", "dirt", "stone", "cobblestone", "oak_planks", "oak_log", "glass", "torch", "sand",
    "stone_bricks", "bricks", "oak_leaves", "white_wool", "red_wool", "blue_wool", "yellow_wool", "lime_wool", "black_wool",
    "sandstone", "gravel", "iron_block", "gold_block", "diamond_block", "oak_slab", "oak_stairs", "oak_fence", "glowstone",
    "bookshelf", "crafting_table", "furnace", "lantern", "sea_lantern", "terracotta", "quartz_block", "obsidian", "chest",
];

/// The crafting table's window id.
const TABLE: i32 = 1;

fn item_id(name: &str) -> Option<u16> {
    ITEMS.iter().position(|n| *n == name).map(|i| i as u16)
}

fn kind_id(name: &str) -> u16 {
    ENTITY_TYPES.iter().position(|n| *n == name).unwrap_or(0) as u16
}

/// A small random number generator (no need for anything better here).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

/// A creature in a singleplayer world.
struct Mob {
    id: i32,
    kind: &'static str,
    body: Player,
    health: f32,
    hostile: bool,
    /// Wandering: the way it's heading (NaN: standing) and for how long.
    wander_yaw: f32,
    wander: u32,
    cooldown: u32,
    fuse: u32,
    hurt: u32,
}

impl Mob {
    fn speed(&self) -> f32 {
        match self.kind {
            "spider" => 0.8,
            "zombie" => 0.5,
            "skeleton" | "creeper" => 0.55,
            _ => 0.35,
        }
    }
}

fn max_health(kind: &str) -> f32 {
    match kind {
        "chicken" => 4.0,
        "sheep" | "pig" => 8.0,
        "cow" => 10.0,
        "spider" => 16.0,
        _ => 20.0,
    }
}

pub struct LocalWorld {
    pub name: String,
    seed: u64,
    survival: bool,
    dir: PathBuf,
    spawn: (f64, f64, f64),
    /// Changed blocks: position → state.
    edits: Mutex<HashMap<(i32, i32, i32), u16>>,
    loaded: Mutex<HashSet<(i32, i32)>>,
    running: AtomicBool,
    dirty: AtomicBool,
    /// Chunks whose light needs working out again (a block changed).
    relight: Mutex<HashSet<(i32, i32)>>,
    health: Mutex<f32>,
    fall_start: Mutex<Option<f64>>,
    mobs: Mutex<HashMap<i32, Mob>>,
    next_id: AtomicI32,
    dice: Mutex<Dice>,
    /// The game's own world generation (None: OxideMC's simple one).
    gen: Option<Arc<crate::world::gen::chunk::Generator>>,
}

impl LocalWorld {
    fn roll(&self) -> f64 {
        self.dice.lock().map(|mut d| d.unit()).unwrap_or(0.5)
    }

    fn save(&self, game: &Game) {
        let _ = std::fs::create_dir_all(&self.dir);
        let (x, y, z, yaw, pitch) = game.player.lock().map(|p| (p.x, p.y, p.z, p.yaw, p.pitch)).unwrap_or_default();
        let health = self.health.lock().map(|h| *h).unwrap_or(20.0);
        let mut out = format!(
            "seed {}\nmode {}\ngen {}\nplayer {x} {y} {z} {yaw} {pitch}\nhealth {health}\n",
            self.seed,
            if self.survival { "survival" } else { "creative" },
            if self.gen.is_some() { "vanilla" } else { "classic" }
        );
        if let Ok(inv) = game.inventory.lock() {
            for (i, s) in inv.player.iter().enumerate() {
                if let Some(s) = s {
                    out.push_str(&format!("item {i} {} {}\n", s.item_name(), s.count));
                }
            }
        }
        if let Ok(edits) = self.edits.lock() {
            for ((bx, by, bz), s) in edits.iter() {
                out.push_str(&format!("{bx} {by} {bz} {s}\n"));
            }
        }
        let tmp = self.dir.join("world.txt.part");
        if let Ok(mut f) = std::fs::File::create(&tmp) {
            if f.write_all(out.as_bytes()).is_ok() {
                let _ = std::fs::rename(&tmp, self.dir.join("world.txt"));
            }
        }
        self.dirty.store(false, Ordering::SeqCst);
    }

    fn record(&self, x: i32, y: i32, z: i32, state: u16) {
        if let Ok(mut e) = self.edits.lock() {
            e.insert((x, y, z), state);
        }
        self.dirty.store(true, Ordering::SeqCst);
        // Light can change up to 15 blocks away: this chunk and its neighbours.
        if let Ok(mut r) = self.relight.lock() {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    r.insert(((x >> 4) + dx, (z >> 4) + dz));
                }
            }
        }
    }

    fn set_health(&self, game: &Game, h: f32) {
        let h = h.clamp(0.0, 20.0);
        let changed = self
            .health
            .lock()
            .map(|mut cur| {
                let c = (*cur - h).abs() > 0.01;
                *cur = h;
                c
            })
            .unwrap_or(false);
        if changed {
            emit(Event::Health { health: h, food: 20 });
        }
        if h <= 0.0 {
            self.die(game);
        }
    }

    fn hurt_player(&self, game: &Game, amount: f32) {
        if !self.survival || amount <= 0.0 {
            return;
        }
        let h = self.health.lock().map(|h| *h).unwrap_or(20.0);
        sound::play("entity.player.hurt", 1.0, 1.0);
        self.set_health(game, h - amount);
    }

    fn die(&self, game: &Game) {
        emit(Event::Chat { text: "You died! Back to where you started.".into(), kind: "system".into() });
        if let Ok(mut p) = game.player.lock() {
            p.x = self.spawn.0;
            p.y = self.spawn.1;
            p.z = self.spawn.2;
            p.vx = 0.0;
            p.vy = 0.0;
            p.vz = 0.0;
            p.prev = (p.x, p.y, p.z);
        }
        if let Ok(mut f) = self.fall_start.lock() {
            *f = None;
        }
        if let Ok(mut h) = self.health.lock() {
            *h = 20.0;
        }
        emit(Event::Health { health: 20.0, food: 20 });
    }

    /// Puts items into the player's inventory (hotbar first). Returns what
    /// didn't fit.
    fn give(&self, game: &Game, name: &str, mut count: i32) -> i32 {
        let Some(item) = item_id(name) else { return count };
        {
            let Ok(mut inv) = game.inventory.lock() else { return count };
            let order: Vec<usize> = (36..45).chain(9..36).collect();
            for &i in &order {
                if let Some(s) = inv.player[i].as_mut() {
                    if s.item == item && s.count < 64 {
                        let add = count.min(64 - s.count);
                        s.count += add;
                        count -= add;
                    }
                }
                if count == 0 {
                    break;
                }
            }
            for &i in &order {
                if count == 0 {
                    break;
                }
                if inv.player[i].is_none() {
                    let add = count.min(64);
                    inv.player[i] = Some(ItemStack { item, count: add, ..Default::default() });
                    count -= add;
                }
            }
            if inv.open.is_some() {
                inv.mirror_to_open();
            }
        }
        game.emit_inventory();
        count
    }

    /// Uses up one of the held item (survival).
    fn use_held(&self, game: &Game) {
        if !self.survival {
            return;
        }
        let slot = 36 + game.held_slot();
        if let Ok(mut inv) = game.inventory.lock() {
            if let Some(s) = inv.player[slot].as_mut() {
                s.count -= 1;
                if s.count <= 0 {
                    inv.player[slot] = None;
                }
            }
            if inv.open.is_some() {
                inv.mirror_to_open();
            }
        }
        game.emit_inventory();
    }

    /// A block broken by the player: gone, saved, and (survival) dropped
    /// into the inventory.
    fn broke(&self, game: &Game, x: i32, y: i32, z: i32, state: u16) {
        game.set_block(x, y, z, 0);
        self.record(x, y, z, 0);
        if self.survival {
            let tool = game.held_item().unwrap_or_default();
            if let Some((item, n)) = drop_of(state, &tool, self.roll()) {
                self.give(game, &item, n);
            }
        }
    }

    /// A packet the game sent, as a server would take it.
    pub fn handle(&self, game: &Game, packet: &[u8]) {
        let mut r = Reader::new(packet);
        let Ok(id) = r.varint() else { return };
        match id {
            play_sb::PLAYER_ACTION => {
                let (Ok(action), Ok(pos)) = (r.varint(), r.i64()) else { return };
                let (x, y, z) = crate::world::chunk::unpack_block_pos(pos);
                if action == 3 || action == 4 {
                    // Dropping the held item: it's gone (no item entities yet).
                    let slot = 36 + game.held_slot();
                    if let Ok(mut inv) = game.inventory.lock() {
                        if action == 3 {
                            inv.player[slot] = None;
                        } else if let Some(s) = inv.player[slot].as_mut() {
                            s.count -= 1;
                            if s.count <= 0 {
                                inv.player[slot] = None;
                            }
                        }
                    }
                    game.emit_inventory();
                    return;
                }
                let Some(state) = game.world.lock().ok().and_then(|w| w.block(x, y, z)) else { return };
                if state == 0 {
                    return;
                }
                let hardness = block_of(state as u32).hardness;
                if hardness < 0.0 {
                    // Bedrock: put it back if the game took it away.
                    game.set_block(x, y, z, state);
                    return;
                }
                let instant = !self.survival || hardness == 0.0;
                if (action == 0 && instant) || (action == 2 && self.survival) {
                    self.broke(game, x, y, z, state);
                }
            }
            play_sb::USE_ITEM_ON => {
                let Ok(_hand) = r.varint() else { return };
                let Ok(pos) = r.i64() else { return };
                let Ok(face) = r.varint() else { return };
                let cursor_y = {
                    let _ = r.f32();
                    r.f32().unwrap_or(0.5)
                };
                let (hx, hy, hz) = crate::world::chunk::unpack_block_pos(pos);
                let target = game.world.lock().ok().and_then(|w| w.block(hx, hy, hz)).unwrap_or(0);
                let sneaking = game.player.lock().map(|p| p.sneaking).unwrap_or(false);
                let target_name = crate::world::blocks::BLOCKS[crate::world::block::block_index(target as u32)].name;
                if !sneaking && target_name == "crafting_table" {
                    self.open_table(game);
                    return;
                }
                let Some(item) = game.held_item() else { return };
                let dir = match face {
                    0 => Dir::Down,
                    1 => Dir::Up,
                    2 => Dir::North,
                    3 => Dir::South,
                    4 => Dir::West,
                    _ => Dir::East,
                };
                let (dx, dy, dz) = dir.offset();
                let (x, y, z) = (hx + dx, hy + dy, hz + dz);
                let Some(state) = placed_state(&item, dir, cursor_y, game) else { return };
                // Not inside the player.
                let blocked = game
                    .player
                    .lock()
                    .map(|p| {
                        let (px, pz) = (p.x, p.z);
                        (x as f64) < px + 0.3 && (x as f64 + 1.0) > px - 0.3 && (z as f64) < pz + 0.3 && (z as f64 + 1.0) > pz - 0.3
                            && (y as f64) < p.y + p.height() && (y as f64 + 1.0) > p.y
                    })
                    .unwrap_or(false);
                let empty = game.world.lock().ok().and_then(|w| w.block(x, y, z)).map(|s| s == 0 || shape(s).is_liquid()).unwrap_or(false);
                let solid = !matches!(shape(state), Shape::Air | Shape::Hidden | Shape::Water | Shape::Lava);
                if (blocked && solid) || !empty {
                    return;
                }
                game.server_block(x, y, z, state);
                self.record(x, y, z, state);
                self.use_held(game);
            }
            play_sb::ATTACK => {
                let Ok(target) = r.varint() else { return };
                self.attack(game, target);
            }
            play_sb::CONTAINER_CLICK => {
                let (Ok(_window), Ok(_state), Ok(slot), Ok(button), Ok(mode)) = (r.varint(), r.varint(), r.i16(), r.u8(), r.varint()) else { return };
                self.click(game, slot, button, mode);
                game.emit_inventory();
            }
            play_sb::CONTAINER_CLOSE => self.close_grid(game),
            _ => {}
        }
    }

    fn open_table(&self, game: &Game) {
        if let Ok(mut inv) = game.inventory.lock() {
            inv.open = Some(Window { id: TABLE, menu: "crafting".into(), title: "Crafting".into(), slots: vec![None; 46], state: 0 });
            inv.mirror_to_open();
        }
        game.emit_inventory();
        emit(Event::OpenScreen {});
    }

    /// Hands back whatever is left in a crafting grid (and on the cursor).
    fn close_grid(&self, game: &Game) {
        let mut back = Vec::new();
        if let Ok(mut inv) = game.inventory.lock() {
            match inv.open.as_mut() {
                Some(w) => {
                    for i in 1..10.min(w.slots.len()) {
                        if let Some(s) = w.slots[i].take() {
                            back.push(s);
                        }
                    }
                    w.slots[0] = None;
                }
                None => {
                    for i in 1..5 {
                        if let Some(s) = inv.player[i].take() {
                            back.push(s);
                        }
                    }
                    inv.player[0] = None;
                }
            }
            if let Some(c) = inv.carried.take() {
                back.push(c);
            }
        }
        for s in back {
            self.give(game, s.item_name(), s.count);
        }
    }

    /// Inventory clicks, worked out here, with crafting.
    fn click(&self, game: &Game, slot: i16, button: u8, mode: i32) {
        let Ok(mut guard) = game.inventory.lock() else { return };
        let inv = &mut *guard;
        let table = inv.open.as_ref().map(|w| w.id == TABLE).unwrap_or(false);
        if inv.open.is_some() && !table {
            return;
        }
        if slot == -999 {
            inv.carried = None;
            return;
        }
        let creative = !self.survival;
        let (grid, size, player_start): (Vec<usize>, usize, usize) = if table { ((1..10).collect(), 3, 10) } else { ((1..5).collect(), 2, 9) };
        let mut carried = inv.carried.take();
        {
            let slots: &mut Vec<Option<ItemStack>> = match inv.open.as_mut() {
                Some(w) => &mut w.slots,
                None => &mut inv.player,
            };
            let i = slot as usize;
            if i >= slots.len() {
                inv.carried = carried;
                return;
            }
            let craft = |slots: &mut Vec<Option<ItemStack>>| {
                let g: Vec<Option<u16>> = grid.iter().map(|&g| slots[g].as_ref().map(|s| s.item)).collect();
                slots[0] = crate::crafting::craft(&g, size).map(|(item, count)| ItemStack { item, count, ..Default::default() });
            };
            let take_once = |slots: &mut Vec<Option<ItemStack>>| {
                for &g in &grid {
                    if let Some(s) = slots[g].as_mut() {
                        s.count -= 1;
                        if s.count <= 0 {
                            slots[g] = None;
                        }
                    }
                }
            };
            if i == 0 {
                // Taking what the grid makes.
                if mode == 1 {
                    for _ in 0..64 {
                        let Some(result) = slots[0].clone() else { break };
                        let target = (player_start..slots.len())
                            .find(|&j| slots[j].as_ref().map_or(false, |s| s.item == result.item && s.count + result.count <= 64))
                            .or_else(|| (player_start..slots.len()).find(|&j| slots[j].is_none()));
                        let Some(j) = target else { break };
                        match slots[j].as_mut() {
                            Some(s) => s.count += result.count,
                            None => slots[j] = Some(result),
                        }
                        take_once(slots);
                        craft(slots);
                    }
                } else if let Some(result) = slots[0].clone() {
                    match carried.as_mut() {
                        None => {
                            carried = Some(result);
                            take_once(slots);
                        }
                        Some(c) if c.item == result.item && c.count + result.count <= 64 => {
                            c.count += result.count;
                            take_once(slots);
                        }
                        _ => {}
                    }
                }
            } else if mode == 1 {
                // Shift-click: hotbar ↔ the rest (or out of the grid).
                if let Some(stack) = slots[i].take() {
                    let n = slots.len();
                    let hotbar = n - 10..n - 1;
                    let main = player_start..n - 10;
                    let range: Vec<usize> = if hotbar.contains(&i) { main.collect() } else { hotbar.collect() };
                    match range.into_iter().find(|&j| slots[j].is_none()) {
                        Some(j) => slots[j] = Some(stack),
                        None => slots[i] = Some(stack),
                    }
                }
            } else {
                let here = slots[i].take();
                match (carried.take(), here) {
                    (Some(c), Some(h)) if c.item == h.item => {
                        let mut h = h;
                        let add = if button == 1 { 1 } else { c.count }.min(64 - h.count);
                        h.count += add;
                        slots[i] = Some(h);
                        if c.count - add > 0 {
                            carried = Some(ItemStack { count: c.count - add, ..c });
                        }
                    }
                    (Some(c), None) if button == 1 => {
                        slots[i] = Some(ItemStack { count: 1, ..c.clone() });
                        if c.count > 1 {
                            carried = Some(ItemStack { count: c.count - 1, ..c });
                        }
                    }
                    (Some(c), here) => {
                        slots[i] = Some(c);
                        carried = here;
                    }
                    (None, Some(h)) if button == 1 && h.count > 1 => {
                        let half = (h.count + 1) / 2;
                        carried = Some(ItemStack { count: half, ..h.clone() });
                        slots[i] = Some(ItemStack { count: h.count - half, ..h });
                    }
                    (None, here) => {
                        // Creative: picking up from the inventory copies it.
                        if creative && !grid.contains(&i) {
                            slots[i] = here.clone();
                        }
                        carried = here;
                    }
                }
            }
            craft(slots);
        }
        inv.carried = carried;
        if table {
            inv.mirror_from_open();
        }
    }

    // ------------------------------------------------------------ mobs

    fn attack(&self, game: &Game, id: i32) {
        let (px, py, pz) = game.player.lock().map(|p| (p.x, p.y, p.z)).unwrap_or_default();
        let damage = weapon_damage(&game.held_item().unwrap_or_default());
        let mut killed = None;
        if let Ok(mut mobs) = self.mobs.lock() {
            let Some(m) = mobs.get_mut(&id) else { return };
            if m.hurt > 0 {
                return;
            }
            m.health -= damage;
            m.hurt = 10;
            let (dx, dz) = (m.body.x - px, m.body.z - pz);
            let len = (dx * dx + dz * dz).sqrt().max(0.01);
            m.body.vx += dx / len * 0.45;
            m.body.vz += dz / len * 0.45;
            m.body.vy = 0.36;
            if !m.hostile {
                // Run away.
                m.wander_yaw = (-dx).atan2(dz).to_degrees() as f32 + 180.0;
                m.wander = 60;
            }
            sound::play_at(&format!("entity.{}.hurt", m.kind), 1.0, 1.0, [m.body.x, m.body.y, m.body.z], [px, py, pz]);
            if m.health <= 0.0 {
                killed = mobs.remove(&id);
            }
        }
        if let Some(m) = killed {
            if let Ok(mut es) = game.entities.lock() {
                es.list.remove(&id);
            }
            sound::play_at(&format!("entity.{}.death", m.kind), 1.0, 1.0, [m.body.x, m.body.y, m.body.z], [px, py, pz]);
            if self.survival {
                let drops = {
                    let mut dice = self.dice.lock().unwrap_or_else(|e| e.into_inner());
                    mob_drops(m.kind, &mut dice)
                };
                for (item, n) in drops {
                    if n > 0 {
                        self.give(game, item, n);
                    }
                }
            }
        }
    }

    fn spawn_mob(&self, game: &Game, kind: &'static str, x: f64, y: f64, z: f64) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let yaw = (self.roll() * 360.0) as f32;
        let body = Player { x, y, z, prev: (x, y, z), yaw, placed: true, ..Default::default() };
        let hostile = matches!(kind, "zombie" | "skeleton" | "creeper" | "spider");
        if let Ok(mut es) = game.entities.lock() {
            let pos = [x, y, z];
            es.list.insert(
                id,
                Entity { id, uuid: id as u128, kind: kind_id(kind), target: pos, pos, prev: pos, yaw, pitch: 0.0, head_yaw: yaw, swing: 0.0, amount: 0.0 },
            );
        }
        if let Ok(mut mobs) = self.mobs.lock() {
            mobs.insert(id, Mob { id, kind, body, health: max_health(kind), hostile, wander_yaw: f32::NAN, wander: 0, cooldown: 0, fuse: 0, hurt: 0 });
        }
    }

    /// Looks for a place to put a new mob near the player.
    fn try_spawn(&self, game: &Game, px: f64, pz: f64, night: bool) {
        let (passive, hostile) =
            self.mobs.lock().map(|m| (m.values().filter(|m| !m.hostile).count(), m.values().filter(|m| m.hostile).count())).unwrap_or((99, 99));
        let want_hostile = night && hostile < 8 && self.roll() < 0.6;
        if !want_hostile && passive >= 10 {
            return;
        }
        let angle = self.roll() * std::f64::consts::TAU;
        let dist = 24.0 + self.roll() * 20.0;
        let (x, z) = ((px + angle.cos() * dist).floor() as i32, (pz + angle.sin() * dist).floor() as i32);
        let spot = {
            let Ok(w) = game.world.lock() else { return };
            if !w.is_loaded(x, z) {
                return;
            }
            let mut found = None;
            for y in (terrain::MIN_Y + 1..terrain::MIN_Y + terrain::HEIGHT - 2).rev() {
                let Some(s) = w.block(x, y, z) else { return };
                if s == 0 {
                    continue;
                }
                if shape(s) == Shape::Cube && w.block(x, y + 1, z) == Some(0) && w.block(x, y + 2, z) == Some(0) {
                    found = Some((y + 1, s));
                }
                break;
            }
            found
        };
        let Some((y, ground)) = spot else { return };
        let grass = state_of("grass_block", &[]) == Some(ground);
        let (fx, fy, fz) = (x as f64 + 0.5, y as f64, z as f64 + 0.5);
        if want_hostile {
            let kinds = ["zombie", "skeleton", "creeper", "spider", "zombie"];
            let kind = kinds[(self.roll() * kinds.len() as f64) as usize % kinds.len()];
            self.spawn_mob(game, kind, fx, fy, fz);
        } else if grass && passive < 10 {
            let kinds = ["cow", "pig", "sheep", "chicken"];
            let kind = kinds[(self.roll() * kinds.len() as f64) as usize % kinds.len()];
            // Animals come in small groups.
            for i in 0..(2 + (self.roll() * 2.0) as i32) {
                self.spawn_mob(game, kind, fx + (i % 2) as f64, fy, fz + (i / 2) as f64);
            }
        }
    }

    /// One tick of the world: mobs, falling, healing.
    fn tick(&self, game: &Game, tick: u64) {
        let (px, py, pz, on_ground, flying, in_fluid) =
            game.player.lock().map(|p| (p.x, p.y, p.z, p.on_ground, p.flying, p.in_water || p.in_lava)).unwrap_or_default();
        let survival = self.survival;
        if survival {
            // Falling.
            let landed = {
                let Ok(mut f) = self.fall_start.lock() else { return };
                if flying || in_fluid {
                    *f = None;
                    None
                } else if !on_ground {
                    *f = Some(f.map_or(py, |s| s.max(py)));
                    None
                } else {
                    f.take()
                }
            };
            if let Some(start) = landed {
                let fall = start - py - 3.0;
                if fall > 0.0 {
                    self.hurt_player(game, fall.ceil() as f32);
                }
            }
            if py < (terrain::MIN_Y - 64) as f64 && tick % 10 == 0 {
                self.hurt_player(game, 4.0);
            }
            if tick % 80 == 0 {
                let h = self.health.lock().map(|h| *h).unwrap_or(20.0);
                if h < 20.0 {
                    self.set_health(game, h + 1.0);
                }
            }
        }
        let daylight = game.daylight();
        let night = daylight < 0.45;
        if tick % 20 == 0 {
            self.try_spawn(game, px, pz, night);
        }

        // Mobs think and move.
        let mut explode = Vec::new();
        let mut hits = 0.0f32;
        let mut gone = Vec::new();
        {
            let Ok(world) = game.world.lock() else { return };
            let Ok(mut mobs) = self.mobs.lock() else { return };
            let mut dice = self.dice.lock().unwrap_or_else(|e| e.into_inner());
            for m in mobs.values_mut() {
                let (dx, dy, dz) = (px - m.body.x, py - m.body.y, pz - m.body.z);
                let dist = (dx * dx + dz * dz).sqrt();
                if dist > 112.0 || (m.hostile && dist > 80.0) || !world.is_loaded(m.body.x.floor() as i32, m.body.z.floor() as i32) {
                    gone.push(m.id);
                    continue;
                }
                m.cooldown = m.cooldown.saturating_sub(1);
                m.hurt = m.hurt.saturating_sub(1);
                let mut input = Input::default();
                let chasing = m.hostile && survival && dist < 16.0 && dy.abs() < 6.0;
                if chasing {
                    m.body.yaw = (-dx).atan2(dz).to_degrees() as f32;
                    if m.kind == "creeper" && dist < 3.0 {
                        if m.fuse == 0 {
                            sound::play_at("entity.creeper.primed", 1.0, 0.5, [m.body.x, m.body.y, m.body.z], [px, py, pz]);
                        }
                        m.fuse += 1;
                        if m.fuse >= 30 {
                            explode.push(m.id);
                        }
                    } else {
                        if m.fuse > 0 && dist > 7.0 {
                            m.fuse = 0;
                        }
                        input.forward = m.speed();
                    }
                    let reach = if m.kind == "spider" { 1.8 } else { 1.5 };
                    if m.kind != "creeper" && dist < reach && dy.abs() < 1.6 && m.cooldown == 0 {
                        m.cooldown = 20;
                        hits += if m.kind == "zombie" { 3.0 } else { 2.0 };
                    }
                } else {
                    if m.wander == 0 {
                        if dice.below(100) < 40 {
                            m.wander_yaw = (dice.unit() * 360.0) as f32;
                            m.wander = 40 + dice.below(60) as u32;
                        } else {
                            m.wander = 30 + dice.below(60) as u32;
                            m.wander_yaw = f32::NAN;
                        }
                    }
                    m.wander -= 1;
                    if !m.wander_yaw.is_nan() {
                        m.body.yaw += ((m.wander_yaw - m.body.yaw + 540.0).rem_euclid(360.0) - 180.0) * 0.2;
                        input.forward = m.speed();
                    }
                }
                if m.body.horizontal_collision && m.body.on_ground && input.forward > 0.0 {
                    input.jump = true;
                }
                m.body.tick(&world, input);
                // Burning in the sun.
                if matches!(m.kind, "zombie" | "skeleton") && daylight > 0.8 && tick % 20 == 0 {
                    let (sky, _) = world.light(m.body.x.floor() as i32, (m.body.y + 1.6).floor() as i32, m.body.z.floor() as i32);
                    if sky >= 15 && !m.body.in_water {
                        m.health -= 2.0;
                        if m.health <= 0.0 {
                            gone.push(m.id);
                        }
                    }
                }
                // Now and then, a sound.
                if dice.below(400) == 0 && dist < 16.0 {
                    let ambient = match m.kind {
                        "pig" | "cow" | "sheep" | "chicken" | "zombie" | "skeleton" | "spider" => format!("entity.{}.ambient", m.kind),
                        _ => String::new(),
                    };
                    if !ambient.is_empty() {
                        sound::play_at(&ambient, 0.6, 1.0, [m.body.x, m.body.y, m.body.z], [px, py, pz]);
                    }
                }
            }
            for id in &gone {
                mobs.remove(id);
            }
            // Show where they are now.
            if let Ok(mut es) = game.entities.lock() {
                for id in &gone {
                    es.list.remove(id);
                }
                for m in mobs.values() {
                    if let Some(e) = es.list.get_mut(&m.id) {
                        e.target = [m.body.x, m.body.y, m.body.z];
                        e.yaw = m.body.yaw;
                        e.head_yaw = m.body.yaw;
                    }
                }
            }
        }
        if hits > 0.0 {
            self.hurt_player(game, hits);
        }
        for id in explode {
            self.explode(game, id, px, py, pz);
        }
    }

    fn explode(&self, game: &Game, id: i32, px: f64, py: f64, pz: f64) {
        let Some(m) = self.mobs.lock().ok().and_then(|mut m| m.remove(&id)) else { return };
        if let Ok(mut es) = game.entities.lock() {
            es.list.remove(&id);
        }
        let (cx, cy, cz) = (m.body.x, m.body.y + 0.5, m.body.z);
        sound::play_at("entity.generic.explode", 4.0, 1.0, [cx, cy, cz], [px, py, pz]);
        let d = ((px - cx).powi(2) + (py - cy).powi(2) + (pz - cz).powi(2)).sqrt();
        if d < 7.0 {
            self.hurt_player(game, ((1.0 - d / 7.0) * 22.0) as f32);
        }
        // A crater.
        let r = 2.6f64;
        let mut broken = Vec::new();
        if let Ok(w) = game.world.lock() {
            for x in (cx - r).floor() as i32..=(cx + r).floor() as i32 {
                for y in (cy - r).floor() as i32..=(cy + r).floor() as i32 {
                    for z in (cz - r).floor() as i32..=(cz + r).floor() as i32 {
                        let dd = (x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2) + (z as f64 + 0.5 - cz).powi(2);
                        if dd > r * r * (0.7 + self.roll() * 0.3) {
                            continue;
                        }
                        if let Some(s) = w.block(x, y, z) {
                            let h = block_of(s as u32).hardness;
                            if s != 0 && (0.0..20.0).contains(&h) {
                                broken.push((x, y, z));
                            }
                        }
                    }
                }
            }
        }
        for (x, y, z) in broken {
            game.set_block(x, y, z, 0);
            self.record(x, y, z, 0);
        }
    }
}

/// What a broken block gives: (item, count).
fn drop_of(state: u16, tool: &str, roll: f64) -> Option<(String, i32)> {
    let name = crate::world::blocks::BLOCKS[crate::world::block::block_index(state as u32)].name;
    if !harvestable(state, tool) {
        return None;
    }
    let props = crate::world::block::state_props(state as u32);
    let double = props.contains(&("type", "double"));
    let item = |s: &str, k: i32| Some((s.to_string(), k));
    let base = name.strip_prefix("deepslate_").unwrap_or(name);
    let r = match base {
        "stone" => item("cobblestone", 1),
        "grass_block" | "dirt_path" | "farmland" | "mycelium" | "podzol" => item("dirt", 1),
        "coal_ore" => item("coal", 1),
        "iron_ore" => item("raw_iron", 1),
        "gold_ore" => item("raw_gold", 1),
        "copper_ore" => item("raw_copper", 2 + (roll * 4.0) as i32),
        "diamond_ore" => item("diamond", 1),
        "emerald_ore" => item("emerald", 1),
        "redstone_ore" => item("redstone", 4 + (roll * 2.0) as i32),
        "lapis_ore" => item("lapis_lazuli", 4 + (roll * 5.0) as i32),
        "glass" | "glass_pane" | "ice" | "bedrock" | "air" | "water" | "lava" | "fire" => None,
        "short_grass" | "tall_grass" | "fern" | "large_fern" => {
            if roll < 0.125 {
                item("wheat_seeds", 1)
            } else {
                None
            }
        }
        "gravel" => item(if roll < 0.1 { "flint" } else { "gravel" }, 1),
        "snow_block" => item("snowball", 4),
        "wall_torch" => item("torch", 1),
        "soul_wall_torch" => item("soul_torch", 1),
        "clay" => item("clay_ball", 4),
        "glowstone" => item("glowstone_dust", 2 + (roll * 3.0) as i32),
        b if b.ends_with("_leaves") => {
            if roll < 0.05 {
                item(&b.replace("_leaves", "_sapling"), 1)
            } else if roll > 0.98 {
                item("stick", 1)
            } else {
                None
            }
        }
        b if b.ends_with("_wall_sign") => item(&b.replace("_wall_sign", "_sign"), 1),
        b if b.ends_with("_bed") && props.contains(&("part", "head")) => None,
        b if b.ends_with("_door") && props.contains(&("half", "upper")) => None,
        _ => item(name, if double { 2 } else { 1 }),
    };
    r.filter(|(s, k)| *k > 0 && item_id(s).is_some())
}

fn mob_drops(kind: &str, dice: &mut Dice) -> Vec<(&'static str, i32)> {
    let mut up_to = |n: u64| dice.below(n + 1) as i32;
    match kind {
        "cow" => vec![("beef", 1 + up_to(2)), ("leather", up_to(2))],
        "pig" => vec![("porkchop", 1 + up_to(2))],
        "sheep" => vec![("white_wool", 1), ("mutton", 1 + up_to(1))],
        "chicken" => vec![("chicken", 1), ("feather", up_to(2))],
        "zombie" => vec![("rotten_flesh", up_to(2))],
        "skeleton" => vec![("bone", up_to(2)), ("arrow", up_to(2))],
        "creeper" => vec![("gunpowder", up_to(2))],
        "spider" => vec![("string", up_to(2))],
        _ => vec![],
    }
}

fn weapon_damage(item: &str) -> f32 {
    let tier = match item.split('_').next().unwrap_or("") {
        "stone" | "copper" => 1.0,
        "iron" => 2.0,
        "diamond" => 3.0,
        "netherite" => 4.0,
        _ => 0.0,
    };
    if item.ends_with("_sword") {
        4.0 + tier
    } else if item.ends_with("_axe") {
        3.0 + tier
    } else if item.ends_with("_pickaxe") || item.ends_with("_shovel") {
        2.0 + tier * 0.5
    } else {
        1.0
    }
}

/// The state a block item places as, facing the right way where it matters.
fn placed_state(item: &str, face: Dir, cursor_y: f32, game: &Game) -> Option<u16> {
    let yaw = game.player.lock().map(|p| p.yaw).unwrap_or(0.0);
    // The way the player looks, for stairs and furnaces.
    let facing = match (((yaw.rem_euclid(360.0) + 45.0) / 90.0) as i32) % 4 {
        0 => "south",
        1 => "west",
        2 => "north",
        _ => "east",
    };
    let opposite = match facing {
        "south" => "north",
        "west" => "east",
        "north" => "south",
        _ => "west",
    };
    match item {
        "torch" | "soul_torch" if !matches!(face, Dir::Up | Dir::Down) => {
            let f = match face {
                Dir::North => "north",
                Dir::South => "south",
                Dir::West => "west",
                _ => "east",
            };
            state_of(&item.replace("torch", "wall_torch"), &[("facing", f)])
        }
        "torch" | "soul_torch" if face == Dir::Down => None,
        n if n.ends_with("_log") || n.ends_with("_wood") || n == "hay_block" || n.ends_with("_stem") => {
            let axis = match face {
                Dir::East | Dir::West => "x",
                Dir::North | Dir::South => "z",
                _ => "y",
            };
            state_of(n, &[("axis", axis)])
        }
        n if n.ends_with("_slab") => {
            let top = face == Dir::Down || (face != Dir::Up && cursor_y > 0.5);
            state_of(n, &[("type", if top { "top" } else { "bottom" })])
        }
        n if n.ends_with("_stairs") => {
            let top = face == Dir::Down || (face != Dir::Up && cursor_y > 0.5);
            state_of(n, &[("facing", facing), ("half", if top { "top" } else { "bottom" })])
        }
        "furnace" | "chest" | "carved_pumpkin" | "jack_o_lantern" => state_of(item, &[("facing", opposite)]),
        n => state_of(n, &[]),
    }
}

static LOCAL: Mutex<Option<(Arc<LocalWorld>, Arc<Game>)>> = Mutex::new(None);

fn worlds_dir() -> Option<PathBuf> {
    crate::assets::data_dir().map(|d| d.join("worlds"))
}

/// Saved worlds: (folder name, seed, survival).
pub fn list() -> Vec<(String, u64, bool)> {
    let Some(dir) = worlds_dir() else { return Vec::new() };
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(e.path().join("world.txt")).unwrap_or_default();
            let seed = text.lines().find_map(|l| l.strip_prefix("seed ")).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            let survival = text.lines().any(|l| l.trim() == "mode survival");
            out.push((name, seed, survival));
        }
    }
    out.sort();
    out
}

fn safe_name(name: &str) -> String {
    let safe: String = name.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '_' || *c == '-').collect();
    safe.trim().to_string()
}

pub fn delete(name: &str) {
    if let Some(dir) = worlds_dir() {
        let safe = safe_name(name);
        if !safe.is_empty() {
            let _ = std::fs::remove_dir_all(dir.join(safe));
        }
    }
}

/// Opens (or creates) a world and starts playing it.
pub fn start(name: String, seed: Option<u64>, survival: bool) {
    stop();
    let safe = safe_name(&name);
    let safe = if safe.is_empty() { "World".to_string() } else { safe };
    let Some(dir) = worlds_dir().map(|d| d.join(&safe)) else {
        emit(Event::Disconnected { reason: "Storage isn't ready yet.".into() });
        return;
    };
    // Load what's saved.
    let saved = std::fs::read_to_string(dir.join("world.txt")).unwrap_or_default();
    let mut saved_seed = None;
    let mut saved_mode = None;
    let mut saved_gen: Option<String> = None;
    let mut player: Option<Vec<f64>> = None;
    let mut health = 20.0f32;
    let mut items: Vec<(usize, String, i32)> = Vec::new();
    let mut edits = HashMap::new();
    for l in saved.lines() {
        if let Some(v) = l.strip_prefix("seed ") {
            saved_seed = v.trim().parse::<u64>().ok();
        } else if let Some(v) = l.strip_prefix("gen ") {
            saved_gen = Some(v.trim().to_string());
        } else if let Some(v) = l.strip_prefix("mode ") {
            saved_mode = Some(v.trim() == "survival");
        } else if let Some(v) = l.strip_prefix("player ") {
            player = Some(v.split_whitespace().filter_map(|x| x.parse().ok()).collect());
        } else if let Some(v) = l.strip_prefix("health ") {
            health = v.trim().parse().unwrap_or(20.0);
        } else if let Some(v) = l.strip_prefix("item ") {
            let p: Vec<&str> = v.split_whitespace().collect();
            if p.len() == 3 {
                if let (Ok(i), Ok(n)) = (p[0].parse(), p[2].parse()) {
                    items.push((i, p[1].to_string(), n));
                }
            }
        } else {
            let v: Vec<i64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() == 4 {
                edits.insert((v[0] as i32, v[1] as i32, v[2] as i32), v[3].clamp(0, u16::MAX as i64) as u16);
            }
        }
    }
    // Worlds from before modes existed are creative.
    let is_new = saved.is_empty();
    let survival = saved_mode.unwrap_or(if is_new { survival } else { false });
    let seed = saved_seed.or(seed).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
    });
    // New worlds use the game's own world generation when the game files
    // are here; older worlds keep the generator they were made with.
    let want_vanilla = match saved_gen.as_deref() {
        Some("vanilla") => true,
        Some(_) => false,
        None => is_new,
    };
    let gen = if want_vanilla {
        emit(Event::Status { text: "Reading the game's world settings…".into() });
        match crate::worldgen::from_game_files(seed) {
            Ok(g) => Some(Arc::new(g)),
            Err(e) => {
                emit(Event::Chat { text: format!("Using OxideMC's simple world generator ({e})"), kind: "system".into() });
                None
            }
        }
    } else {
        None
    };
    if gen.is_some() {
        emit(Event::Status { text: "Finding a place to start…".into() });
    }
    let spawn = match &gen {
        Some(g) => find_spawn(g),
        None => terrain::spawn(seed),
    };
    let world = Arc::new(LocalWorld {
        name: safe.clone(),
        seed,
        survival,
        dir,
        spawn,
        edits: Mutex::new(edits),
        loaded: Mutex::new(HashSet::new()),
        running: AtomicBool::new(true),
        dirty: AtomicBool::new(is_new),
        relight: Mutex::new(HashSet::new()),
        health: Mutex::new(health.max(1.0)),
        fall_start: Mutex::new(None),
        mobs: Mutex::new(HashMap::new()),
        next_id: AtomicI32::new(1_000_000),
        dice: Mutex::new(Dice(seed | 1)),
        gen,
    });
    let writer = Arc::new(Mutex::new(crate::conn::Writer::local()));
    let game = Game::new(writer, terrain::MIN_Y, terrain::HEIGHT);
    game.set_local(world.clone());
    if survival {
        game.set_mode(0);
        game.set_abilities(0, 0.05);
    } else {
        game.set_mode(1);
        game.set_abilities(0x04 | 0x08 | 0x01, 0.05);
    }
    game.set_day_time(1000, 1.0);
    if let Ok(mut p) = game.player.lock() {
        match player.as_deref() {
            Some([px, py, pz, yaw, pitch]) => {
                p.x = *px;
                p.y = *py;
                p.z = *pz;
                p.yaw = *yaw as f32;
                p.pitch = *pitch as f32;
            }
            _ => {
                p.x = spawn.0;
                p.y = spawn.1;
                p.z = spawn.2;
            }
        }
        p.prev = (p.x, p.y, p.z);
        p.placed = true;
    }
    if let Ok(mut inv) = game.inventory.lock() {
        if is_new && !survival {
            for (i, name) in START_ITEMS.iter().enumerate() {
                let slot = if i < 9 { 36 + i } else { i };
                if let (true, Some(item)) = (slot < 45, item_id(name)) {
                    inv.player[slot] = Some(ItemStack { item, count: 64, ..Default::default() });
                }
            }
        }
        for (i, name, n) in &items {
            if let (true, Some(item)) = (*i < inv.player.len(), item_id(name)) {
                inv.player[*i] = Some(ItemStack { item, count: *n, ..Default::default() });
            }
        }
    }
    game.start();
    crate::begin_game(game.clone());
    if let Ok(mut l) = LOCAL.lock() {
        *l = Some((world.clone(), game.clone()));
    }
    let mode = if survival { "survival" } else { "creative" };
    emit(Event::Joined { server: format!("{safe} ({mode})"), version: crate::proto::ids::GAME_VERSION.into() });
    game.emit_inventory();
    emit(Event::Health { health: health.max(1.0), food: 20 });

    // The world's own tick: mobs, falls, healing.
    {
        let (world, game) = (world.clone(), game.clone());
        thread::spawn(move || {
            let mut next = Instant::now();
            let mut tick = 0u64;
            while world.running.load(Ordering::SeqCst) {
                next += Duration::from_millis(50);
                world.tick(&game, tick);
                tick += 1;
                let now = Instant::now();
                if next > now {
                    thread::sleep(next - now);
                } else {
                    next = now;
                }
            }
        });
    }

    // Keep chunks generated around the player, and save now and then.
    thread::spawn(move || {
        let mut last_save = Instant::now();
        while world.running.load(Ordering::SeqCst) {
            let (px, pz) = game.player.lock().map(|p| ((p.x.floor() as i32) >> 4, (p.z.floor() as i32) >> 4)).unwrap_or((0, 0));
            let radius = crate::settings().view_distance as i32;
            // Changed blocks first: work their light out again.
            let relight: Vec<(i32, i32)> = world.relight.lock().map(|mut r| r.drain().collect()).unwrap_or_default();
            for (cx, cz) in relight {
                let light = game.world.lock().ok().filter(|w| w.is_loaded(cx * 16, cz * 16)).map(|w| light::compute(&w, cx, cz));
                if let Some(light) = light {
                    game.apply_light(cx, cz, light);
                }
            }
            // Nearest missing chunk first.
            let mut wanted: Vec<(i32, i32)> = Vec::new();
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    wanted.push((px + dx, pz + dz));
                }
            }
            wanted.sort_by_key(|&(x, z)| (x - px).abs().max((z - pz).abs()));
            let missing: Vec<(i32, i32)> = {
                let loaded = world.loaded.lock().map(|l| l.clone()).unwrap_or_default();
                wanted.into_iter().filter(|c| !loaded.contains(c)).take(4).collect()
            };
            for (cx, cz) in &missing {
                match &world.gen {
                    Some(g) => {
                        let sections = g.generate(*cx, *cz);
                        game.load_chunk(*cx, *cz, sections, None);
                    }
                    None => {
                        let (sections, light) = terrain::generate(world.seed, *cx, *cz);
                        game.load_chunk(*cx, *cz, sections, Some(light));
                    }
                }
                // Put back the player's changes in this chunk.
                let changes: Vec<((i32, i32, i32), u16)> = world
                    .edits
                    .lock()
                    .map(|e| e.iter().filter(|((x, _, z), _)| (x >> 4, z >> 4) == (*cx, *cz)).map(|(k, v)| (*k, *v)).collect())
                    .unwrap_or_default();
                for ((x, y, z), s) in changes {
                    game.set_block(x, y, z, s);
                }
                // Proper light: caves, overhangs, torches the player placed.
                let light = game.world.lock().ok().map(|w| light::compute(&w, *cx, *cz));
                if let Some(light) = light {
                    game.apply_light(*cx, *cz, light);
                }
                if let Ok(mut l) = world.loaded.lock() {
                    l.insert((*cx, *cz));
                }
            }
            // Let far chunks go.
            let far: Vec<(i32, i32)> = world
                .loaded
                .lock()
                .map(|l| l.iter().copied().filter(|&(x, z)| (x - px).abs().max((z - pz).abs()) > radius + 2).collect())
                .unwrap_or_default();
            for (cx, cz) in far {
                game.unload_chunk(cx, cz);
                if let Ok(mut l) = world.loaded.lock() {
                    l.remove(&(cx, cz));
                }
            }
            if world.dirty.load(Ordering::SeqCst) && last_save.elapsed() > Duration::from_secs(20) {
                world.save(&game);
                last_save = Instant::now();
            }
            if missing.is_empty() {
                thread::sleep(Duration::from_millis(150));
            }
        }
    });
}

/// A dry place to start near the middle of the world.
fn find_spawn(g: &crate::world::gen::chunk::Generator) -> (f64, f64, f64) {
    let watery = |b: &str| b.contains("ocean") || b.contains("river") || b == "beach" || b.contains("swamp");
    let mut spot = (0, 0);
    'search: for r in 0..24 {
        for i in 0..(r * 8).max(1) {
            let a = i as f64 / (r * 8).max(1) as f64 * std::f64::consts::TAU;
            let (x, z) = ((a.cos() * r as f64 * 64.0) as i32, (a.sin() * r as f64 * 64.0) as i32);
            if !watery(g.biome(x, 64, z)) {
                spot = (x, z);
                break 'search;
            }
        }
    }
    let (cx, cz) = (spot.0 >> 4, spot.1 >> 4);
    let sections = g.generate(cx, cz);
    let (lx, lz) = ((spot.0 & 15) as usize, (spot.1 & 15) as usize);
    for y in (g.min_y..g.min_y + g.height - 2).rev() {
        let ly = (y - g.min_y) as usize;
        let s = sections[ly >> 4].as_ref().map(|sec| sec[crate::world::chunk::section_index(lx, ly & 15, lz)]).unwrap_or(0);
        if s != 0 {
            return (spot.0 as f64 + 0.5, y as f64 + 1.0, spot.1 as f64 + 0.5);
        }
    }
    (spot.0 as f64 + 0.5, 100.0, spot.1 as f64 + 0.5)
}

/// Saves and closes the singleplayer world, if one is open.
pub fn stop() -> bool {
    let Some((world, game)) = LOCAL.lock().ok().and_then(|mut l| l.take()) else { return false };
    world.running.store(false, Ordering::SeqCst);
    world.close_grid(&game);
    world.save(&game);
    game.stop();
    crate::end_game(&game);
    emit(Event::Disconnected { reason: format!("Saved {}", world.name) });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops() {
        let stone = state_of("stone", &[]).unwrap();
        assert_eq!(drop_of(stone, "", 0.5), None);
        assert_eq!(drop_of(stone, "wooden_pickaxe", 0.5), Some(("cobblestone".into(), 1)));
        let grass = state_of("grass_block", &[]).unwrap();
        assert_eq!(drop_of(grass, "", 0.5), Some(("dirt".into(), 1)));
        let log = state_of("oak_log", &[]).unwrap();
        assert_eq!(drop_of(log, "", 0.5), Some(("oak_log".into(), 1)));
        let slab = state_of("oak_slab", &[("type", "double")]).unwrap();
        assert_eq!(drop_of(slab, "", 0.5), Some(("oak_slab".into(), 2)));
        assert_eq!(weapon_damage("diamond_sword"), 7.0);
        assert_eq!(weapon_damage(""), 1.0);
    }
}
