//! Singleplayer: a world on the device with no server. The game runs as
//! usual; the packets it would send are answered here instead. Terrain
//! comes from the seed, and every block the player changes is saved.
//!
//! This first version is creative: fly, break instantly, and build from an
//! inventory of common blocks.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::game::Game;
use crate::proto::ids::play_sb;
use crate::proto::items::ItemStack;
use crate::proto::registries::ITEMS;
use crate::proto::wire::Reader;
use crate::world::block::state_of;
use crate::world::model::Dir;
use crate::world::{light, terrain};
use crate::{emit, Event};

const START_ITEMS: &[&str] = &[
    "grass_block", "dirt", "stone", "cobblestone", "oak_planks", "oak_log", "glass", "torch", "sand",
    "stone_bricks", "bricks", "oak_leaves", "white_wool", "red_wool", "blue_wool", "yellow_wool", "lime_wool", "black_wool",
    "sandstone", "gravel", "iron_block", "gold_block", "diamond_block", "oak_slab", "oak_stairs", "oak_fence", "glowstone",
    "bookshelf", "crafting_table", "furnace", "lantern", "sea_lantern", "terracotta", "quartz_block", "obsidian", "spruce_planks",
];

pub struct LocalWorld {
    pub name: String,
    seed: u64,
    dir: PathBuf,
    /// Changed blocks: position → state.
    edits: Mutex<HashMap<(i32, i32, i32), u16>>,
    loaded: Mutex<HashSet<(i32, i32)>>,
    held: Mutex<usize>,
    running: AtomicBool,
    dirty: AtomicBool,
    /// Chunks whose light needs working out again (a block changed).
    relight: Mutex<HashSet<(i32, i32)>>,
}

impl LocalWorld {
    fn save(&self, game: &Game) {
        let _ = std::fs::create_dir_all(&self.dir);
        let (x, y, z, yaw, pitch) = game.player.lock().map(|p| (p.x, p.y, p.z, p.yaw, p.pitch)).unwrap_or_default();
        let mut out = format!("seed {}\nplayer {x} {y} {z} {yaw} {pitch}\n", self.seed);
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

    fn held_block(&self, game: &Game) -> Option<String> {
        let slot = *self.held.lock().ok()?;
        let inv = game.inventory.lock().ok()?;
        let stack = inv.player.get(36 + slot)?.as_ref()?;
        Some(stack.item_name().to_string())
    }

    /// A packet the game sent, as a server would take it.
    pub fn handle(&self, game: &Game, packet: &[u8]) {
        let mut r = Reader::new(packet);
        let Ok(id) = r.varint() else { return };
        match id {
            play_sb::SET_CARRIED_ITEM => {
                if let Ok(slot) = r.i16() {
                    if let Ok(mut h) = self.held.lock() {
                        *h = slot.clamp(0, 8) as usize;
                    }
                }
            }
            play_sb::PLAYER_ACTION => {
                let (Ok(action), Ok(pos)) = (r.varint(), r.i64()) else { return };
                let (x, y, z) = crate::world::chunk::unpack_block_pos(pos);
                // Creative: a start breaks (the game has already cleared it).
                if action == 0 || action == 2 {
                    let bedrock = state_of("bedrock", &[]);
                    let was = game.world.lock().ok().and_then(|w| w.block(x, y, z));
                    if was.is_some() && was == bedrock {
                        game.set_block(x, y, z, bedrock.unwrap_or(0));
                    } else {
                        game.set_block(x, y, z, 0);
                        self.record(x, y, z, 0);
                    }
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
                let Some(item) = self.held_block(game) else { return };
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
                let empty = game.world.lock().ok().and_then(|w| w.block(x, y, z)).map(|s| s == 0 || crate::world::block::shape(s).is_liquid()).unwrap_or(false);
                if blocked || !empty {
                    return;
                }
                game.server_block(x, y, z, state);
                self.record(x, y, z, state);
            }
            play_sb::CONTAINER_CLICK => {
                let (Ok(_window), Ok(_state), Ok(slot), Ok(button), Ok(mode)) = (r.varint(), r.varint(), r.i16(), r.u8(), r.varint()) else { return };
                click(game, slot, button, mode);
                game.emit_inventory();
            }
            play_sb::PLAYER_ABILITIES => {}
            _ => {}
        }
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
        "torch" if !matches!(face, Dir::Up | Dir::Down) => {
            let f = match face {
                Dir::North => "north",
                Dir::South => "south",
                Dir::West => "west",
                _ => "east",
            };
            state_of("wall_torch", &[("facing", f)])
        }
        "torch" if face == Dir::Down => None,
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
        "furnace" => state_of("furnace", &[("facing", opposite)]),
        n => state_of(n, &[]),
    }
}

/// Inventory clicks, worked out here (creative: stacks never run out).
fn click(game: &Game, slot: i16, button: u8, mode: i32) {
    let Ok(mut inv) = game.inventory.lock() else { return };
    if slot == -999 {
        inv.carried = None;
        return;
    }
    let i = slot as usize;
    if i >= inv.player.len() {
        return;
    }
    match mode {
        // Shift-click: hotbar ↔ main inventory.
        1 => {
            let Some(stack) = inv.player[i].take() else { return };
            let range: Vec<usize> = if (36..45).contains(&i) { (9..36).collect() } else { (36..45).collect() };
            match range.into_iter().find(|&j| inv.player[j].is_none()) {
                Some(j) => inv.player[j] = Some(stack),
                None => inv.player[i] = Some(stack),
            }
        }
        _ => {
            let carried = inv.carried.take();
            let here = inv.player[i].take();
            match (carried, here) {
                (Some(c), Some(h)) if c.item == h.item => {
                    let mut h = h;
                    h.count = (h.count + if button == 1 { 1 } else { c.count }).min(64);
                    inv.player[i] = Some(h);
                    if button == 1 && c.count > 1 {
                        inv.carried = Some(ItemStack { count: c.count - 1, ..c });
                    }
                }
                (Some(c), here) if button == 1 && here.is_none() => {
                    inv.player[i] = Some(ItemStack { count: 1, ..c.clone() });
                    if c.count > 1 {
                        inv.carried = Some(ItemStack { count: c.count - 1, ..c });
                    }
                }
                (Some(c), here) => {
                    inv.player[i] = Some(c);
                    inv.carried = here;
                }
                (None, Some(h)) if button == 1 && h.count > 1 => {
                    let half = (h.count + 1) / 2;
                    inv.carried = Some(ItemStack { count: half, ..h.clone() });
                    inv.player[i] = Some(ItemStack { count: h.count - half, ..h });
                }
                (None, here) => inv.carried = here,
            }
        }
    }
}

static LOCAL: Mutex<Option<(Arc<LocalWorld>, Arc<Game>)>> = Mutex::new(None);

fn worlds_dir() -> Option<PathBuf> {
    crate::assets::data_dir().map(|d| d.join("worlds"))
}

/// Saved worlds: (folder name, seed).
pub fn list() -> Vec<(String, u64)> {
    let Some(dir) = worlds_dir() else { return Vec::new() };
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let seed = std::fs::read_to_string(e.path().join("world.txt"))
                .ok()
                .and_then(|t| t.lines().next().and_then(|l| l.strip_prefix("seed ")).and_then(|s| s.trim().parse().ok()))
                .unwrap_or(0);
            out.push((name, seed));
        }
    }
    out.sort();
    out
}

pub fn delete(name: &str) {
    if let Some(dir) = worlds_dir() {
        let safe: String = name.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '_' || *c == '-').collect();
        if !safe.is_empty() {
            let _ = std::fs::remove_dir_all(dir.join(safe));
        }
    }
}

/// Opens (or creates) a world and starts playing it.
pub fn start(name: String, seed: Option<u64>) {
    stop();
    let safe: String = name.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '_' || *c == '-').collect();
    let safe = if safe.trim().is_empty() { "World".to_string() } else { safe.trim().to_string() };
    let Some(dir) = worlds_dir().map(|d| d.join(&safe)) else {
        emit(Event::Disconnected { reason: "Storage isn't ready yet.".into() });
        return;
    };
    // Load what's saved.
    let saved = std::fs::read_to_string(dir.join("world.txt")).unwrap_or_default();
    let mut lines = saved.lines();
    let saved_seed = lines.next().and_then(|l| l.strip_prefix("seed ")).and_then(|s| s.trim().parse::<u64>().ok());
    let seed = saved_seed.or(seed).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
    });
    let player: Option<Vec<f64>> = lines
        .next()
        .and_then(|l| l.strip_prefix("player "))
        .map(|l| l.split_whitespace().filter_map(|v| v.parse().ok()).collect());
    let mut edits = HashMap::new();
    for l in lines {
        let v: Vec<i64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() == 4 {
            edits.insert((v[0] as i32, v[1] as i32, v[2] as i32), v[3].clamp(0, u16::MAX as i64) as u16);
        }
    }
    let world = Arc::new(LocalWorld {
        name: safe.clone(),
        seed,
        dir,
        edits: Mutex::new(edits),
        loaded: Mutex::new(HashSet::new()),
        held: Mutex::new(0),
        running: AtomicBool::new(true),
        dirty: AtomicBool::new(false),
        relight: Mutex::new(HashSet::new()),
    });
    let writer = Arc::new(Mutex::new(crate::conn::Writer::local()));
    let game = Game::new(writer, terrain::MIN_Y, terrain::HEIGHT);
    game.set_local(world.clone());
    game.set_mode(1);
    game.set_abilities(0x04 | 0x08 | 0x01, 0.05);
    game.set_day_time(1000, 1.0);
    {
        let (x, y, z) = terrain::spawn(seed);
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
                    p.x = x;
                    p.y = y;
                    p.z = z;
                }
            }
            p.prev = (p.x, p.y, p.z);
            p.placed = true;
        }
    }
    if let Ok(mut inv) = game.inventory.lock() {
        for (i, name) in START_ITEMS.iter().enumerate() {
            let slot = if i < 9 { 36 + i } else { i };
            if slot >= 45 {
                break;
            }
            if let Some(item) = ITEMS.iter().position(|n| n == name) {
                inv.player[slot] = Some(ItemStack { item: item as u16, count: 64, ..Default::default() });
            }
        }
    }
    game.start();
    crate::begin_game(game.clone());
    if let Ok(mut l) = LOCAL.lock() {
        *l = Some((world.clone(), game.clone()));
    }
    emit(Event::Joined { server: format!("{safe} (singleplayer)"), version: crate::proto::ids::GAME_VERSION.into() });
    game.emit_inventory();
    emit(Event::Health { health: 20.0, food: 20 });

    // Keep chunks generated around the player, and save now and then.
    thread::spawn(move || {
        let mut last_save = Instant::now();
        while world.running.load(Ordering::SeqCst) {
            let (px, pz) = game.player.lock().map(|p| ((p.x.floor() as i32) >> 4, (p.z.floor() as i32) >> 4)).unwrap_or((0, 0));
            let radius = crate::settings().view_distance as i32;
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
            // Changed blocks first: work their light out again.
            let relight: Vec<(i32, i32)> = world.relight.lock().map(|mut r| r.drain().collect()).unwrap_or_default();
            for (cx, cz) in relight {
                let light = game.world.lock().ok().filter(|w| w.is_loaded(cx * 16, cz * 16)).map(|w| light::compute(&w, cx, cz));
                if let Some(light) = light {
                    game.apply_light(cx, cz, light);
                }
            }
            for (cx, cz) in &missing {
                let (sections, light) = terrain::generate(world.seed, *cx, *cz);
                game.load_chunk(*cx, *cz, sections, Some(light));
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

/// Saves and closes the singleplayer world, if one is open.
pub fn stop() -> bool {
    let Some((world, game)) = LOCAL.lock().ok().and_then(|mut l| l.take()) else { return false };
    world.running.store(false, Ordering::SeqCst);
    world.save(&game);
    game.stop();
    crate::end_game(&game);
    emit(Event::Disconnected { reason: format!("Saved {}", world.name) });
    true
}
