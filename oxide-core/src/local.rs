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
use crate::{emit, survival, Event};

const START_ITEMS: &[&str] = &[
    "grass_block", "dirt", "stone", "cobblestone", "oak_planks", "oak_log", "glass", "torch", "sand",
    "stone_bricks", "bricks", "oak_leaves", "white_wool", "red_wool", "blue_wool", "yellow_wool", "lime_wool", "black_wool",
    "sandstone", "gravel", "iron_block", "gold_block", "diamond_block", "oak_slab", "oak_stairs", "oak_fence", "glowstone",
    "bookshelf", "crafting_table", "furnace", "lantern", "sea_lantern", "terracotta", "quartz_block", "obsidian", "chest",
];

/// The crafting table's window id, and any other container's.
const TABLE: i32 = 1;
const BOX: i32 = 2;
const LOOM: i32 = 3;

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

/// A chest, furnace or other block that keeps items.
#[derive(Clone, Debug)]
struct Container {
    menu: &'static str,
    slots: Vec<Option<ItemStack>>,
    /// Furnaces: fuel left and how long this fuel lasts, cooking done and
    /// how long this item takes (ticks).
    burn: i32,
    burn_total: i32,
    cook: i32,
    cook_total: i32,
}

impl Container {
    fn new(menu: &'static str) -> Container {
        Container { menu, slots: vec![None; own_size(menu)], burn: 0, burn_total: 0, cook: 0, cook_total: 0 }
    }
}

/// Where the shared ender chest is kept.
const ENDER: (i32, i32, i32) = (0, i32::MIN, 0);

fn own_size(menu: &str) -> usize {
    match menu {
        "furnace" | "blast_furnace" | "smoker" => 3,
        "generic_3x3" => 9,
        "hopper" => 5,
        _ => 27,
    }
}

/// The window a block opens: (menu, title).
fn container_of(block: &str) -> Option<(&'static str, &'static str)> {
    Some(match block {
        "chest" => ("generic_9x3", "Chest"),
        "trapped_chest" => ("generic_9x3", "Chest"),
        "barrel" => ("generic_9x3", "Barrel"),
        "ender_chest" => ("generic_9x3", "Ender Chest"),
        "furnace" => ("furnace", "Furnace"),
        "blast_furnace" => ("blast_furnace", "Blast Furnace"),
        "smoker" => ("smoker", "Smoker"),
        "dispenser" => ("generic_3x3", "Dispenser"),
        "dropper" => ("generic_3x3", "Dropper"),
        "hopper" => ("hopper", "Hopper"),
        _ => return None,
    })
}

fn cook_kind(menu: &str) -> Option<u8> {
    match menu {
        "furnace" => Some(0),
        "blast_furnace" => Some(1),
        "smoker" => Some(2),
        _ => None,
    }
}

/// The block's name.
fn name_of(state: u16) -> &'static str {
    crate::world::blocks::BLOCKS[crate::world::block::block_index(state as u32)].name
}

fn prop(state: u16, key: &str) -> Option<&'static str> {
    crate::world::block::state_props(state as u32).into_iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// The same block with one property changed.
fn with_prop(state: u16, key: &str, value: &str) -> Option<u16> {
    let mut props = crate::world::block::state_props(state as u32);
    for p in props.iter_mut() {
        if p.0 == key {
            p.1 = Box::leak(value.to_string().into_boxed_str());
        }
    }
    let props: Vec<(&str, &str)> = props.iter().map(|(k, v)| (*k, *v)).collect();
    state_of(name_of(state), &props)
}

fn facing_offset(f: &str) -> (i32, i32) {
    match f {
        "north" => (0, -1),
        "south" => (0, 1),
        "west" => (-1, 0),
        _ => (1, 0),
    }
}

/// A loom: what patterns it offers now, and the banner it would make.
fn loom_update(w: &mut Window) {
    let pattern_item = w.slots.get(2).and_then(|s| s.as_ref()).map(|s| s.item_name());
    let ready = w.slots.first().and_then(|s| s.as_ref()).is_some() && w.slots.get(1).and_then(|s| s.as_ref()).is_some();
    w.options = if ready { crate::world::banner::choices(pattern_item) } else { Vec::new() };
    if w.chosen.as_ref().map_or(false, |c| !w.options.contains(c)) {
        w.chosen = None;
    }
    let result = (|| {
        let banner = w.slots.first()?.as_ref()?;
        let colour = crate::world::banner::dye_of(w.slots.get(1)?.as_ref()?.item_name())?.to_string();
        let pattern = w.chosen.clone()?;
        if banner.patterns.len() >= crate::world::banner::MAX_LAYERS {
            return None;
        }
        let mut out = ItemStack { count: 1, ..banner.clone() };
        out.patterns.push((pattern, colour));
        Some(out)
    })();
    if w.slots.len() > 3 {
        w.slots[3] = result;
    }
}

/// The other half of a double chest.
fn chest_partner(state: u16, x: i32, y: i32, z: i32) -> Option<(i32, i32, i32)> {
    let (dx, dz) = facing_offset(prop(state, "facing")?);
    // Clockwise of the facing, seen from above (north → east).
    let (cx, cz) = (-dz, dx);
    // A left half joins the chest clockwise of it; a right half the one
    // the other way (as the game connects them).
    match prop(state, "type")? {
        "left" => Some((x + cx, y, z + cz)),
        "right" => Some((x - cx, y, z - cz)),
        _ => None,
    }
}

/// The other half of a bed, door or tall plant.
fn partner(state: u16, x: i32, y: i32, z: i32) -> Option<(i32, i32, i32)> {
    let name = name_of(state);
    if name.ends_with("_bed") {
        let (dx, dz) = facing_offset(prop(state, "facing")?);
        return Some(if prop(state, "part")? == "foot" { (x + dx, y, z + dz) } else { (x - dx, y, z - dz) });
    }
    match prop(state, "half")? {
        "upper" => Some((x, y - 1, z)),
        "lower" => Some((x, y + 1, z)),
        _ => None,
    }
}

fn player_name() -> String {
    crate::ACCOUNT.lock().ok().and_then(|a| a.as_ref().map(|a| a.name.clone())).filter(|n| !n.is_empty()).unwrap_or_else(|| "Player".into())
}

/// An item lying on the ground.
struct Dropped {
    stack: ItemStack,
    body: Player,
    age: u32,
    delay: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Player,
    Table,
    Box,
    Furnace,
    Loom,
}

/// Puts a stack into the first slots in `range` that take it (filling
/// matching stacks first). Returns what's left.
fn move_into(slots: &mut [Option<ItemStack>], mut stack: ItemStack, range: &[usize]) -> Option<ItemStack> {
    let max = survival::max_stack(stack.item_name());
    for &j in range {
        if let Some(s) = slots[j].as_mut() {
            if s.item == stack.item && s.damage == stack.damage && s.patterns == stack.patterns && s.count < max {
                let add = stack.count.min(max - s.count);
                s.count += add;
                stack.count -= add;
                if stack.count == 0 {
                    return None;
                }
            }
        }
    }
    for &j in range {
        if slots[j].is_none() {
            slots[j] = Some(stack);
            return None;
        }
    }
    Some(stack)
}

pub struct LocalWorld {
    pub name: String,
    seed: u64,
    survival: bool,
    dir: PathBuf,
    spawn: (f64, f64, f64),
    /// The bed the player last slept in (or tapped).
    bed: Mutex<Option<(i32, i32, i32)>>,
    /// Changed blocks: position → state.
    edits: Mutex<HashMap<(i32, i32, i32), u16>>,
    loaded: Mutex<HashSet<(i32, i32)>>,
    running: AtomicBool,
    dirty: AtomicBool,
    /// Chunks whose light needs working out again (a block changed).
    relight: Mutex<HashSet<(i32, i32)>>,
    health: Mutex<f32>,
    hunger: Mutex<survival::Hunger>,
    /// What last hurt the player (for the death message).
    cause: Mutex<survival::Cause>,
    dead: AtomicBool,
    /// Eating: the item, ticks left, and the hotbar slot it's in.
    eating: Mutex<Option<(String, u32, usize)>>,
    /// Last tick's position, for how tiring moving is.
    moved: Mutex<Option<(f64, f64, bool)>>,
    /// Breath left underwater (ticks, 300 full).
    air: AtomicI32,
    /// The last tap opened or switched something: the item isn't used too.
    used_block: AtomicBool,
    fall_start: Mutex<Option<f64>>,
    mobs: Mutex<HashMap<i32, Mob>>,
    drops: Mutex<HashMap<i32, Dropped>>,
    containers: Mutex<HashMap<(i32, i32, i32), Container>>,
    /// What's written on signs.
    signs: Mutex<HashMap<(i32, i32, i32), [String; 4]>>,
    /// Banner patterns by position (pattern, dye colour).
    banners: Mutex<HashMap<(i32, i32, i32), Vec<(String, String)>>>,
    /// Structure chests not opened yet: their loot table.
    loot: Mutex<HashMap<(i32, i32, i32), String>>,
    /// The container whose window is open.
    /// (Two for a double chest, its left half first.)
    open_box: Mutex<Option<Vec<(i32, i32, i32)>>>,
    next_id: AtomicI32,
    dice: Mutex<Dice>,
    /// The game's own world generation (None: OxideMC's simple one).
    gen: Mutex<Option<Arc<crate::world::gen::chunk::Generator>>>,
}

impl LocalWorld {
    /// The world generation in use (this dimension's).
    fn gen(&self) -> Option<Arc<crate::world::gen::chunk::Generator>> {
        self.gen.lock().ok().and_then(|g| g.clone())
    }

    fn roll(&self) -> f64 {
        self.dice.lock().map(|mut d| d.unit()).unwrap_or(0.5)
    }

    fn save(&self, game: &Game) {
        let _ = std::fs::create_dir_all(&self.dir);
        let (x, y, z, yaw, pitch) = game.player.lock().map(|p| (p.x, p.y, p.z, p.yaw, p.pitch)).unwrap_or_default();
        let health = self.health.lock().map(|h| *h).unwrap_or(20.0);
        let h = self.hunger.lock().map(|h| *h).unwrap_or_default();
        let mut out = format!(
            "seed {}\nmode {}\ngen {}\nplayer {x} {y} {z} {yaw} {pitch}\nhealth {health}\nfood {} {}\ntime {}\n",
            self.seed,
            if self.survival { "survival" } else { "creative" },
            if self.gen().is_some() { "vanilla" } else { "classic" },
            h.food,
            h.saturation,
            game.day_time() as i64,
        );
        if let Some((bx, by, bz)) = self.bed.lock().ok().and_then(|b| *b) {
            out.push_str(&format!("bed {bx} {by} {bz}\n"));
        }
        if let Ok(inv) = game.inventory.lock() {
            for (i, s) in inv.player.iter().enumerate() {
                if let Some(s) = s {
                    out.push_str(&format!("item {i} {} {} {} {}\n", s.item_name(), s.count, s.damage, patterns_text(&s.patterns)));
                }
            }
        }
        if let Ok(boxes) = self.containers.lock() {
            for ((bx, by, bz), c) in boxes.iter() {
                out.push_str(&format!("box {bx} {by} {bz} {} {} {} {} {}\n", c.menu, c.burn, c.burn_total, c.cook, c.cook_total));
                for (i, s) in c.slots.iter().enumerate() {
                    if let Some(s) = s {
                        out.push_str(&format!("slot {bx} {by} {bz} {i} {} {} {} {}\n", s.item_name(), s.count, s.damage, patterns_text(&s.patterns)));
                    }
                }
            }
        }
        if let Ok(b) = self.banners.lock() {
            for ((bx, by, bz), layers) in b.iter() {
                out.push_str(&format!("banner {bx} {by} {bz} {}\n", patterns_text(layers)));
            }
        }
        if let Ok(loot) = self.loot.lock() {
            for ((bx, by, bz), table) in loot.iter() {
                out.push_str(&format!("loot {bx} {by} {bz} {table}\n"));
            }
        }
        if let Ok(signs) = self.signs.lock() {
            for ((bx, by, bz), lines) in signs.iter() {
                let text: Vec<String> = lines.iter().map(|l| escape(l)).collect();
                out.push_str(&format!("sign {bx} {by} {bz} {}\n", text.join("\u{1f}")));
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

    fn food(&self) -> i32 {
        self.hunger.lock().map(|h| h.food).unwrap_or(20)
    }

    fn emit_health(&self) {
        let h = self.health.lock().map(|h| *h).unwrap_or(20.0);
        emit(Event::Health { health: h, food: self.food() });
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
            self.emit_health();
        }
        if h <= 0.0 {
            self.die(game);
        }
    }

    fn hurt_player(&self, game: &Game, amount: f32, cause: survival::Cause) {
        if !self.survival || amount <= 0.0 || self.dead.load(Ordering::SeqCst) {
            return;
        }
        let mut amount = amount;
        if !cause.ignores_armour() {
            // Armour takes some of it, and wears down.
            let Ok(mut inv) = game.inventory.lock() else { return };
            let (mut points, mut tough) = (0, 0.0);
            for s in inv.player[5..9].iter().flatten() {
                let (p, t) = survival::armour(s.item_name());
                points += p;
                tough += t;
            }
            if points > 0 {
                amount = survival::after_armour(amount, points, tough);
                let wear = ((amount / 4.0) as i32).max(1);
                for slot in 5..9 {
                    let broke = match inv.player[slot].as_mut() {
                        Some(s) if s.max_damage > 0 => {
                            s.damage += wear;
                            s.damage >= s.max_damage
                        }
                        _ => false,
                    };
                    if broke {
                        inv.player[slot] = None;
                        sound::play("entity.item.break", 1.0, 1.0);
                    }
                }
                drop(inv);
                game.emit_inventory();
            }
        }
        if let Ok(mut c) = self.cause.lock() {
            *c = cause;
        }
        if let Ok(mut h) = self.hunger.lock() {
            h.exhaust(0.1);
        }
        let h = self.health.lock().map(|h| *h).unwrap_or(20.0);
        sound::play("entity.player.hurt", 1.0, 1.0);
        self.set_health(game, h - amount);
    }

    /// Dying: everything carried falls where the player was, and the death
    /// screen shows until they respawn.
    fn die(&self, game: &Game) {
        if self.dead.swap(true, Ordering::SeqCst) {
            return;
        }
        let cause = self.cause.lock().map(|c| *c).unwrap_or(survival::Cause::Generic);
        let message = cause.message(&player_name());
        let (px, py, pz) = game.player.lock().map(|p| (p.x, p.y, p.z)).unwrap_or_default();
        let mut items = Vec::new();
        if let Ok(mut inv) = game.inventory.lock() {
            for s in inv.player.iter_mut() {
                if let Some(s) = s.take() {
                    items.push(s);
                }
            }
            if let Some(c) = inv.carried.take() {
                items.push(c);
            }
            if let Some(w) = inv.open.as_mut().filter(|w| w.id == TABLE) {
                for s in w.slots.iter_mut().skip(1).take(9) {
                    if let Some(s) = s.take() {
                        items.push(s);
                    }
                }
            }
            inv.open = None;
        }
        if let Ok(mut o) = self.open_box.lock() {
            *o = None;
        }
        // Falling into the void takes the items with you.
        if py > (terrain::MIN_Y - 64) as f64 {
            for s in items {
                self.drop_item(game, s, (px, py + 0.5, pz), None, 40);
            }
        }
        game.emit_inventory();
        if let Ok(mut e) = self.eating.lock() {
            *e = None;
        }
        if let Ok(mut f) = self.fall_start.lock() {
            *f = None;
        }
        emit(Event::Chat { text: message.clone(), kind: "system".into() });
        emit(Event::CloseScreen {});
        emit(Event::Died { message });
    }

    /// Back to the bed (or the world's spawn) after dying.
    fn respawn(&self, game: &Game) {
        if !self.dead.swap(false, Ordering::SeqCst) {
            return;
        }
        let bed = self.bed.lock().ok().and_then(|b| *b);
        let at_bed = bed.filter(|&(x, y, z)| game.world.lock().ok().and_then(|w| w.block(x, y, z)).map_or(true, |s| name_of(s).ends_with("_bed")));
        if bed.is_some() && at_bed.is_none() {
            emit(Event::Chat { text: "You have no home bed, or it was obstructed".into(), kind: "system".into() });
            if let Ok(mut b) = self.bed.lock() {
                *b = None;
            }
        }
        let (x, y, z) = match at_bed {
            Some((bx, by, bz)) => (bx as f64 + 0.5, by as f64 + 0.6, bz as f64 + 0.5),
            None => self.spawn,
        };
        if let Ok(mut p) = game.player.lock() {
            p.x = x;
            p.y = y;
            p.z = z;
            p.vx = 0.0;
            p.vy = 0.0;
            p.vz = 0.0;
            p.prev = (x, y, z);
        }
        if let Ok(mut h) = self.health.lock() {
            *h = 20.0;
        }
        if let Ok(mut h) = self.hunger.lock() {
            *h = survival::Hunger::default();
        }
        if let Ok(mut m) = self.moved.lock() {
            *m = None;
        }
        self.air.store(300, Ordering::SeqCst);
        self.emit_health();
        self.dirty.store(true, Ordering::SeqCst);
    }

    /// Puts a stack into the player's inventory (hotbar first). Returns
    /// what didn't fit.
    fn give_stack(&self, game: &Game, stack: ItemStack) -> Option<ItemStack> {
        let left = {
            let Ok(mut inv) = game.inventory.lock() else { return Some(stack) };
            let order: Vec<usize> = (36..45).chain(9..36).collect();
            let left = move_into(&mut inv.player, stack, &order);
            if inv.open.is_some() {
                inv.mirror_to_open();
            }
            left
        };
        game.emit_inventory();
        left
    }

    /// Puts items into the player's inventory. Returns how many didn't fit.
    fn give(&self, game: &Game, name: &str, count: i32) -> i32 {
        let Some(item) = item_id(name) else { return count };
        let max = survival::max_stack(name);
        let mut left = 0;
        let mut count = count;
        while count > 0 {
            let n = count.min(max);
            count -= n;
            if let Some(rest) = self.give_stack(game, survival::stack(item, n)) {
                left += rest.count;
            }
        }
        left
    }

    /// Items that didn't fit go on the ground by the player.
    fn give_or_drop(&self, game: &Game, name: &str, count: i32) {
        let left = self.give(game, name, count);
        if left > 0 {
            if let Some(item) = item_id(name) {
                let (x, y, z) = game.player.lock().map(|p| (p.x, p.y + 0.5, p.z)).unwrap_or_default();
                self.drop_item(game, survival::stack(item, left), (x, y, z), None, 10);
            }
        }
    }

    /// Puts an item on the ground. `toward`: thrown that way (yaw).
    fn drop_item(&self, game: &Game, stack: ItemStack, at: (f64, f64, f64), toward: Option<(f32, f32)>, delay: u32) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut body = Player { x: at.0, y: at.1, z: at.2, prev: at, placed: true, ..Default::default() };
        match toward {
            Some((yaw, pitch)) => {
                let (y, p) = (yaw.to_radians() as f64, pitch.to_radians() as f64);
                body.vx = -y.sin() * p.cos() * 0.3;
                body.vz = y.cos() * p.cos() * 0.3;
                body.vy = -p.sin() * 0.3 + 0.1;
            }
            None => {
                body.vx = (self.roll() - 0.5) * 0.2;
                body.vz = (self.roll() - 0.5) * 0.2;
                body.vy = 0.2;
            }
        }
        if let Ok(mut es) = game.entities.lock() {
            let pos = [at.0, at.1, at.2];
            es.list.insert(id, Entity { id, uuid: id as u128, kind: kind_id("item"), target: pos, pos, prev: pos, yaw: 0.0, pitch: 0.0, head_yaw: 0.0, swing: 0.0, amount: 0.0 });
        }
        if let Ok(mut d) = self.drops.lock() {
            d.insert(id, Dropped { stack, body, age: 0, delay });
        }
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

    /// Wears down the held tool.
    fn wear_held(&self, game: &Game, amount: i32) {
        if !self.survival {
            return;
        }
        let slot = 36 + game.held_slot();
        let broke = {
            let Ok(mut inv) = game.inventory.lock() else { return };
            let broke = match inv.player[slot].as_mut() {
                Some(s) if s.max_damage > 0 => {
                    s.damage += amount;
                    s.damage >= s.max_damage
                }
                _ => return,
            };
            if broke {
                inv.player[slot] = None;
            }
            broke
        };
        if broke {
            sound::play("entity.item.break", 1.0, 1.0);
        }
        game.emit_inventory();
    }

    /// Takes a container out of the world (its block is gone): its items
    /// fall out.
    fn spill(&self, game: &Game, x: i32, y: i32, z: i32) {
        if let Some(table) = self.loot.lock().ok().and_then(|mut l| l.remove(&(x, y, z))) {
            let mut c = Container::new("generic_9x3");
            crate::loot::fill(&table, &mut c.slots, self.seed ^ (x as i64 as u64) ^ ((z as i64 as u64) << 20) ^ ((y as i64 as u64) << 40));
            if let Ok(mut b) = self.containers.lock() {
                b.entry((x, y, z)).or_insert(c);
            }
        }
        let Some(c) = self.containers.lock().ok().and_then(|mut b| b.remove(&(x, y, z))) else { return };
        if self.open_box.lock().map(|o| o.as_ref().map_or(false, |v| v.contains(&(x, y, z)))).unwrap_or(false) {
            if let Ok(mut o) = self.open_box.lock() {
                *o = None;
            }
            if let Ok(mut inv) = game.inventory.lock() {
                inv.open = None;
            }
            emit(Event::CloseScreen {});
        }
        for s in c.slots.into_iter().flatten() {
            self.drop_item(game, s, (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5), None, 10);
        }
        self.dirty.store(true, Ordering::SeqCst);
    }

    /// A block broken by the player: gone, saved, and (survival) dropped
    /// into the inventory.
    fn broke(&self, game: &Game, x: i32, y: i32, z: i32, state: u16) {
        game.set_block(x, y, z, 0);
        self.record(x, y, z, 0);
        self.spill(game, x, y, z);
        self.forget_sign(game, x, y, z);
        if let Some((ox, oy, oz)) = chest_partner(state, x, y, z) {
            let other = game.world.lock().ok().and_then(|w| w.block(ox, oy, oz)).unwrap_or(0);
            if name_of(other) == name_of(state) {
                if let Some(single) = with_prop(other, "type", "single") {
                    game.set_block(ox, oy, oz, single);
                    self.record(ox, oy, oz, single);
                }
            }
        }
        // Beds, doors and tall plants go in one piece.
        let mut drop_state = state;
        if let Some((ox, oy, oz)) = partner(state, x, y, z) {
            let other = game.world.lock().ok().and_then(|w| w.block(ox, oy, oz)).unwrap_or(0);
            if other != 0 && name_of(other) == name_of(state) {
                game.set_block(ox, oy, oz, 0);
                self.record(ox, oy, oz, 0);
                let lower = prop(state, "half") == Some("upper") || prop(state, "part") == Some("head");
                if lower {
                    drop_state = other;
                }
            }
        }
        if self.survival {
            let tool = game.held_item().unwrap_or_default();
            if let Some((item, n)) = drop_of(drop_state, &tool, self.roll()) {
                // It pops out where the block was.
                let patterns = self.banners.lock().ok().and_then(|mut b| b.remove(&(x, y, z))).unwrap_or_default();
                if !patterns.is_empty() {
                    game.set_banner(x, y, z, None);
                }
                if let Some(id) = item_id(&item) {
                    let max = survival::max_stack(&item);
                    let mut left = n;
                    while left > 0 {
                        let k = left.min(max);
                        left -= k;
                        self.drop_item(game, ItemStack { patterns: patterns.clone(), ..survival::stack(id, k) }, (x as f64 + 0.5, y as f64 + 0.25, z as f64 + 0.5), None, 10);
                    }
                }
            }
            if block_of(state as u32).hardness > 0.0 {
                self.wear_held(game, if tool.ends_with("_sword") { 2 } else { 1 });
            }
            if let Ok(mut h) = self.hunger.lock() {
                h.exhaust(0.005);
            }
        }
    }

    /// A packet the game sent, as a server would take it.
    pub fn handle(&self, game: &Game, packet: &[u8]) {
        let mut r = Reader::new(packet);
        let Ok(id) = r.varint() else { return };
        if self.dead.load(Ordering::SeqCst) {
            if id == play_sb::CLIENT_COMMAND {
                self.respawn(game);
            }
            return;
        }
        match id {
            play_sb::PLAYER_ACTION => {
                let (Ok(action), Ok(pos)) = (r.varint(), r.i64()) else { return };
                let (x, y, z) = crate::world::chunk::unpack_block_pos(pos);
                if action == 3 || action == 4 {
                    // Throwing the held item.
                    let slot = 36 + game.held_slot();
                    let thrown = {
                        let Ok(mut inv) = game.inventory.lock() else { return };
                        let t = match inv.player[slot].as_mut() {
                            Some(s) if action == 4 && s.count > 1 => {
                                s.count -= 1;
                                Some(ItemStack { count: 1, ..s.clone() })
                            }
                            _ => inv.player[slot].take(),
                        };
                        if inv.open.is_some() {
                            inv.mirror_to_open();
                        }
                        t
                    };
                    if let Some(s) = thrown {
                        let (px, py, pz, yaw, pitch) = game.player.lock().map(|p| (p.x, p.y + 1.3, p.z, p.yaw, p.pitch)).unwrap_or_default();
                        self.drop_item(game, s, (px, py, pz), Some((yaw, pitch)), 40);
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
                let interacted = !sneaking && self.interact(game, hx, hy, hz, target);
                self.used_block.store(interacted, Ordering::SeqCst);
                if interacted {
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
                let free = |x: i32, y: i32, z: i32| game.world.lock().ok().and_then(|w| w.block(x, y, z)).map(|s| s == 0 || shape(s).is_liquid()).unwrap_or(false);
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
                let solid = !matches!(shape(state), Shape::Air | Shape::Hidden | Shape::Water | Shape::Lava);
                if (blocked && solid) || !free(x, y, z) {
                    return;
                }
                // Beds, doors and tall plants take two blocks.
                let second = if item.ends_with("_bed") {
                    let (fx, fz) = facing_offset(prop(state, "facing").unwrap_or("south"));
                    state_of(&item, &[("facing", prop(state, "facing").unwrap_or("south")), ("part", "head")]).map(|s| ((x + fx, y, z + fz), s))
                } else if prop(state, "half") == Some("lower") {
                    with_prop(state, "half", "upper").map(|s| ((x, y + 1, z), s))
                } else {
                    None
                };
                if let Some(((sx, sy, sz), _)) = second {
                    if !free(sx, sy, sz) {
                        return;
                    }
                }
                // A chest next to a single chest facing the same way joins it.
                let mut state = state;
                if matches!(name_of(state), "chest" | "trapped_chest") && !sneaking {
                    if let Some((dx, dz)) = prop(state, "facing").map(facing_offset) {
                        let (cx, cz) = (-dz, dx);
                        for (sx, sz, mine, theirs) in [(cx, cz, "left", "right"), (-cx, -cz, "right", "left")] {
                            let other = game.world.lock().ok().and_then(|w| w.block(x + sx, y, z + sz)).unwrap_or(0);
                            if name_of(other) == name_of(state) && prop(other, "type") == Some("single") && prop(other, "facing") == prop(state, "facing") {
                                if let (Some(a), Some(b)) = (with_prop(state, "type", mine), with_prop(other, "type", theirs)) {
                                    state = a;
                                    game.server_block(x + sx, y, z + sz, b);
                                    self.record(x + sx, y, z + sz, b);
                                }
                                break;
                            }
                        }
                    }
                }
                game.server_block(x, y, z, state);
                self.record(x, y, z, state);
                if name_of(state).ends_with("_banner") {
                    let slot = 36 + game.held_slot();
                    let patterns = game.inventory.lock().ok().and_then(|inv| inv.player[slot].as_ref().map(|s| s.patterns.clone())).unwrap_or_default();
                    if !patterns.is_empty() {
                        game.set_banner(x, y, z, Some(layers_for_world(&patterns)));
                        if let Ok(mut b) = self.banners.lock() {
                            b.insert((x, y, z), patterns);
                        }
                    }
                }
                if name_of(state).ends_with("_sign") {
                    emit(Event::EditSign { x, y, z, lines: vec![String::new(); 4] });
                }
                if let Some(((sx, sy, sz), s2)) = second {
                    game.server_block(sx, sy, sz, s2);
                    self.record(sx, sy, sz, s2);
                }
                self.use_held(game);
            }
            play_sb::USE_ITEM => {
                if !self.used_block.swap(false, Ordering::SeqCst) {
                    self.use_item(game);
                }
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

    /// Tapping a block that does something. True if it did.
    fn interact(&self, game: &Game, x: i32, y: i32, z: i32, state: u16) -> bool {
        let name = name_of(state);
        if name == "crafting_table" {
            self.open_table(game);
            return true;
        }
        if name == "loom" {
            if let Ok(mut inv) = game.inventory.lock() {
                let mut w = Window::new(LOOM, "loom", "Loom", 4);
                loom_update(&mut w);
                inv.open = Some(w);
                inv.mirror_to_open();
            }
            game.emit_inventory();
            emit(Event::OpenScreen {});
            return true;
        }
        if let Some((menu, title)) = container_of(name) {
            // A chest won't open with a solid block on top.
            if name.ends_with("chest") {
                let above = game.world.lock().ok().and_then(|w| w.block(x, y + 1, z)).unwrap_or(0);
                if shape(above) == Shape::Cube {
                    return true;
                }
            }
            let mut keys = vec![if name == "ender_chest" { ENDER } else { (x, y, z) }];
            let mut title = title;
            // Half of a double chest: both halves, the left one first.
            if let Some((ox, oy, oz)) = chest_partner(state, x, y, z) {
                let other = game.world.lock().ok().and_then(|w| w.block(ox, oy, oz)).unwrap_or(0);
                if name_of(other) == name && chest_partner(other, ox, oy, oz) == Some((x, y, z)) {
                    if prop(state, "type") == Some("left") {
                        keys.push((ox, oy, oz));
                    } else {
                        keys.insert(0, (ox, oy, oz));
                    }
                    title = "Large Chest";
                }
            }
            self.open_container(game, keys, menu, title);
            if name.ends_with("chest") {
                sound::play(if name == "ender_chest" { "block.ender_chest.open" } else { "block.chest.open" }, 0.5, 1.0);
            } else if name == "barrel" {
                sound::play("block.barrel.open", 0.5, 1.0);
            }
            return true;
        }
        if name.ends_with("_bed") {
            self.sleep(game, x, y, z);
            return true;
        }
        if name.ends_with("_sign") && game.held_item().map_or(true, |i| !i.ends_with("_sign")) {
            let lines = self.signs.lock().ok().and_then(|s| s.get(&(x, y, z)).cloned()).unwrap_or_default();
            emit(Event::EditSign { x, y, z, lines: lines.to_vec() });
            return true;
        }
        let toggles = (name.ends_with("_door") || name.ends_with("_trapdoor") || name.ends_with("_fence_gate")) && !name.starts_with("iron_");
        if toggles {
            let open = prop(state, "open") == Some("true");
            let value = if open { "false" } else { "true" };
            if let Some(s) = with_prop(state, "open", value) {
                game.server_block(x, y, z, s);
                self.record(x, y, z, s);
            }
            if let Some((ox, oy, oz)) = partner(state, x, y, z) {
                let other = game.world.lock().ok().and_then(|w| w.block(ox, oy, oz)).unwrap_or(0);
                if name_of(other) == name {
                    if let Some(s) = with_prop(other, "open", value) {
                        game.server_block(ox, oy, oz, s);
                        self.record(ox, oy, oz, s);
                    }
                }
            }
            let kind = if name.ends_with("_trapdoor") {
                "trapdoor"
            } else if name.ends_with("_fence_gate") {
                "fence_gate"
            } else {
                "door"
            };
            let what = if open { "close" } else { "open" };
            let wood = name.split('_').next().unwrap_or("");
            let event = if kind == "fence_gate" {
                format!("block.fence_gate.{what}")
            } else if wood == "bamboo" || wood == "cherry" {
                format!("block.{wood}_wood_{kind}.{what}")
            } else if name.contains("copper") {
                format!("block.copper_{kind}.{what}")
            } else {
                format!("block.wooden_{kind}.{what}")
            };
            sound::play(&event, 1.0, 1.0);
            return true;
        }
        if name == "lever" {
            let on = prop(state, "powered") == Some("true");
            if let Some(s) = with_prop(state, "powered", if on { "false" } else { "true" }) {
                game.server_block(x, y, z, s);
                self.record(x, y, z, s);
            }
            sound::play("block.lever.click", 0.3, if on { 0.5 } else { 0.6 });
            return true;
        }
        false
    }

    fn forget_sign(&self, game: &Game, x: i32, y: i32, z: i32) {
        if self.signs.lock().ok().and_then(|mut s| s.remove(&(x, y, z))).is_some() {
            game.set_text(x, y, z, None);
            self.dirty.store(true, Ordering::SeqCst);
        }
    }

    /// Tapping a bed: it becomes the place to come back to, and at night
    /// the player sleeps until morning.
    fn sleep(&self, game: &Game, x: i32, y: i32, z: i32) {
        if let Ok(mut b) = self.bed.lock() {
            *b = Some((x, y, z));
        }
        self.dirty.store(true, Ordering::SeqCst);
        let t = game.day_time();
        let say = |text: &str| emit(Event::Chat { text: text.into(), kind: "system".into() });
        if !(12542.0..23460.0).contains(&t) {
            say("Respawn point set. You can only sleep at night.");
            return;
        }
        let monsters = self
            .mobs
            .lock()
            .map(|m| m.values().any(|m| m.hostile && (m.body.x - x as f64).abs() < 8.0 && (m.body.y - y as f64).abs() < 5.0 && (m.body.z - z as f64).abs() < 8.0))
            .unwrap_or(false);
        if monsters {
            say("You may not rest now; there are monsters nearby");
            return;
        }
        game.set_day_time(0, 1.0);
        // Monsters out in the sun don't last.
        say("Respawn point set. Good morning!");
    }

    /// Using the held item on nothing: eating, or putting armour on.
    fn use_item(&self, game: &Game) {
        let Some(item) = game.held_item() else { return };
        let slot = game.held_slot();
        if let Some(armour) = survival::armour_slot(&item) {
            if let Ok(mut inv) = game.inventory.lock() {
                let held = inv.player[36 + slot].take();
                let worn = inv.player[armour].take();
                inv.player[armour] = held;
                inv.player[36 + slot] = worn;
                if inv.open.is_some() {
                    inv.mirror_to_open();
                }
            }
            sound::play("item.armor.equip_generic", 1.0, 1.0);
            game.emit_inventory();
            return;
        }
        if survival::food(&item).is_some() && self.survival && (self.food() < 20 || survival::always_edible(&item)) {
            if let Ok(mut e) = self.eating.lock() {
                if e.is_none() {
                    *e = Some((item.clone(), survival::eat_ticks(&item), slot));
                }
            }
        }
    }

    /// One tick of eating: it takes a moment, then the food is gone.
    fn tick_eating(&self, game: &Game, tick: u64) {
        let Some((item, left, slot)) = self.eating.lock().ok().and_then(|e| e.clone()) else { return };
        // Switched away: stop.
        if game.held_slot() != slot || game.held_item().as_deref() != Some(item.as_str()) {
            if let Ok(mut e) = self.eating.lock() {
                *e = None;
            }
            return;
        }
        if tick % 4 == 0 {
            sound::play(if item == "honey_bottle" { "item.honey_bottle.drink" } else { "entity.generic.eat" }, 0.5, 0.9 + self.roll() as f32 * 0.2);
        }
        if left > 1 {
            if let Ok(mut e) = self.eating.lock() {
                *e = Some((item, left - 1, slot));
            }
            return;
        }
        if let Ok(mut e) = self.eating.lock() {
            *e = None;
        }
        if let Some((points, modifier)) = survival::food(&item) {
            if let Ok(mut h) = self.hunger.lock() {
                h.eat(points, modifier);
            }
        }
        self.use_held(game);
        if let Some(back) = survival::leftover(&item) {
            self.give_or_drop(game, back, 1);
        }
        match item.as_str() {
            "golden_apple" => {
                let h = self.health.lock().map(|h| *h).unwrap_or(20.0);
                self.set_health(game, h + 4.0);
            }
            "enchanted_golden_apple" => self.set_health(game, 20.0),
            _ => {}
        }
        sound::play("entity.player.burp", 0.5, 1.0);
        self.emit_health();
    }

    fn open_table(&self, game: &Game) {
        if let Ok(mut inv) = game.inventory.lock() {
            inv.open = Some(Window::new(TABLE, "crafting", "Crafting", 10));
            inv.mirror_to_open();
        }
        game.emit_inventory();
        emit(Event::OpenScreen {});
    }

    fn open_container(&self, game: &Game, keys: Vec<(i32, i32, i32)>, menu: &'static str, title: &str) {
        // Structure chests get their loot the first time they're opened.
        for k in &keys {
            let table = self.loot.lock().ok().and_then(|mut l| l.remove(k));
            if let Some(table) = table {
                let mut c = Container::new(menu);
                let seed = self.seed ^ (k.0 as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (k.1 as i64 as u64).wrapping_mul(0xC2B2_AE3D) ^ (k.2 as i64 as u64).wrapping_mul(0x1656_67B1);
                crate::loot::fill(&table, &mut c.slots, seed);
                if let Ok(mut boxes) = self.containers.lock() {
                    boxes.entry(*k).or_insert(c);
                }
                self.dirty.store(true, Ordering::SeqCst);
            }
        }
        let parts: Vec<Container> = {
            let Ok(mut boxes) = self.containers.lock() else { return };
            keys.iter().map(|k| boxes.entry(*k).or_insert_with(|| Container::new(menu)).clone()).collect()
        };
        let total: usize = parts.iter().map(|c| c.slots.len()).sum();
        let menu = if parts.len() == 2 { "generic_9x6" } else { menu };
        if let Ok(mut inv) = game.inventory.lock() {
            let mut w = Window::new(BOX, menu, title, total);
            let mut i = 0;
            for c in &parts {
                for s in &c.slots {
                    w.slots[i] = s.clone();
                    i += 1;
                }
            }
            if let Some(c) = parts.first() {
                w.data = [c.burn, c.burn_total, c.cook, c.cook_total];
            }
            inv.open = Some(w);
            inv.mirror_to_open();
        }
        if let Ok(mut o) = self.open_box.lock() {
            *o = Some(keys);
        }
        game.emit_inventory();
        emit(Event::OpenScreen {});
    }

    /// Hands back whatever is left in a crafting grid (and on the cursor),
    /// and puts a container's items away.
    fn close_grid(&self, game: &Game) {
        let mut back = Vec::new();
        let open_box = self.open_box.lock().ok().and_then(|mut o| o.take());
        if let Ok(mut inv) = game.inventory.lock() {
            match inv.open.as_mut() {
                Some(w) if w.id == LOOM => {
                    for i in 0..3.min(w.slots.len()) {
                        if let Some(s) = w.slots[i].take() {
                            back.push(s);
                        }
                    }
                    w.slots[3] = None;
                }
                Some(w) if w.id == TABLE => {
                    for i in 1..10.min(w.slots.len()) {
                        if let Some(s) = w.slots[i].take() {
                            back.push(s);
                        }
                    }
                    w.slots[0] = None;
                }
                Some(_) => {}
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
        if let Some(key) = open_box.and_then(|v| v.first().copied()) {
            if key == ENDER {
                sound::play("block.ender_chest.close", 0.5, 1.0);
            } else {
                let state = game.world.lock().ok().and_then(|w| w.block(key.0, key.1, key.2)).unwrap_or(0);
                match name_of(state) {
                    "chest" | "trapped_chest" => sound::play("block.chest.close", 0.5, 1.0),
                    "barrel" => sound::play("block.barrel.close", 0.5, 1.0),
                    _ => {}
                }
            }
        }
        for s in back {
            if let Some(left) = self.give_stack(game, s) {
                let (x, y, z) = game.player.lock().map(|p| (p.x, p.y + 0.5, p.z)).unwrap_or_default();
                self.drop_item(game, left, (x, y, z), None, 10);
            }
        }
    }

    /// Inventory clicks, worked out here: crafting, armour, containers.
    fn click(&self, game: &Game, slot: i16, button: u8, mode: i32) {
        let mut dropped: Vec<ItemStack> = Vec::new();
        let creative = !self.survival;
        let open_box = self.open_box.lock().ok().and_then(|o| o.clone());
        {
            let Ok(mut guard) = game.inventory.lock() else { return };
            let inv = &mut *guard;
            let (layout, own, menu) = match &inv.open {
                None => (Layout::Player, 0, String::new()),
                Some(w) if w.id == TABLE => (Layout::Table, 0, String::new()),
                Some(w) if w.id == LOOM => (Layout::Loom, 4, w.menu.clone()),
                Some(w) => (if cook_kind(&w.menu).is_some() { Layout::Furnace } else { Layout::Box }, w.slots.len().saturating_sub(36), w.menu.clone()),
            };
            if slot == -999 {
                if let Some(c) = inv.carried.take() {
                    if button == 1 && c.count > 1 {
                        dropped.push(ItemStack { count: 1, ..c.clone() });
                        inv.carried = Some(ItemStack { count: c.count - 1, ..c });
                    } else {
                        dropped.push(c);
                    }
                }
            } else {
                let (grid, size, player_start): (Vec<usize>, usize, usize) = match layout {
                    Layout::Player => ((1..5).collect(), 2, 9),
                    Layout::Table => ((1..10).collect(), 3, 10),
                    _ => (Vec::new(), 0, own),
                };
                let main: Vec<usize> = (player_start..player_start + 27).collect();
                let hotbar: Vec<usize> = (player_start + 27..player_start + 36).collect();
                let everyone: Vec<usize> = main.iter().chain(hotbar.iter()).copied().collect();
                let back_to_player: Vec<usize> = everyone.iter().rev().copied().collect();
                let crafts = matches!(layout, Layout::Player | Layout::Table);
                let output = match layout {
                    Layout::Player | Layout::Table => Some(0),
                    Layout::Furnace => Some(2),
                    Layout::Loom => Some(3),
                    Layout::Box => None,
                };
                let kind = cook_kind(&menu).unwrap_or(0);
                let accepts = |i: usize, name: &str| -> bool {
                    if Some(i) == output {
                        return false;
                    }
                    match layout {
                        Layout::Player if (5..9).contains(&i) => survival::armour_slot(name) == Some(i),
                        Layout::Furnace if i == 1 => survival::fuel(name) > 0 || name == "bucket",
                        Layout::Loom if i == 0 => name.ends_with("_banner"),
                        Layout::Loom if i == 1 => name.ends_with("_dye"),
                        Layout::Loom if i == 2 => name.ends_with("_banner_pattern"),
                        _ => true,
                    }
                };
                let mut carried = inv.carried.take();
                let slots: &mut Vec<Option<ItemStack>> = match inv.open.as_mut() {
                    Some(w) => &mut w.slots,
                    None => &mut inv.player,
                };
                let i = slot as usize;
                if i < slots.len() {
                    let craft = |slots: &mut Vec<Option<ItemStack>>| {
                        if crafts {
                            let g: Vec<Option<u16>> = grid.iter().map(|&g| slots[g].as_ref().map(|s| s.item)).collect();
                            slots[0] = crate::crafting::craft(&g, size).map(|(item, count)| survival::stack(item, count));
                        }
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
                    if Some(i) == output && mode != 4 && mode != 2 {
                        if crafts {
                            // Taking what the grid makes.
                            if mode == 1 {
                                for _ in 0..64 {
                                    let Some(result) = slots[0].clone() else { break };
                                    let mut trial = slots.clone();
                                    if move_into(&mut trial, result, &back_to_player).is_some() {
                                        break;
                                    }
                                    *slots = trial;
                                    take_once(slots);
                                    craft(slots);
                                }
                            } else if let Some(result) = slots[0].clone() {
                                let max = survival::max_stack(result.item_name());
                                match carried.as_mut() {
                                    None => {
                                        carried = Some(result);
                                        take_once(slots);
                                    }
                                    Some(c) if c.item == result.item && c.count + result.count <= max => {
                                        c.count += result.count;
                                        take_once(slots);
                                    }
                                    _ => {}
                                }
                            }
                        } else if layout == Layout::Loom {
                            // The loom's banner: it uses up a banner and a dye.
                            if let Some(out) = slots[i].take() {
                                let taken = if mode == 1 {
                                    match move_into(slots, out.clone(), &back_to_player) {
                                        None => true,
                                        Some(_) => {
                                            slots[i] = Some(out);
                                            false
                                        }
                                    }
                                } else if carried.is_none() {
                                    carried = Some(out);
                                    true
                                } else {
                                    slots[i] = Some(out);
                                    false
                                };
                                if taken {
                                    for j in [0, 1] {
                                        if let Some(s) = slots[j].as_mut() {
                                            s.count -= 1;
                                            if s.count <= 0 {
                                                slots[j] = None;
                                            }
                                        }
                                    }
                                    sound::play("ui.loom.take_result", 1.0, 1.0);
                                }
                            }
                        } else if let Some(out) = slots[i].take() {
                            // A furnace's output.
                            if mode == 1 {
                                slots[i] = move_into(slots, out, &back_to_player);
                            } else {
                                let max = survival::max_stack(out.item_name());
                                match carried.as_mut() {
                                    None => carried = Some(out),
                                    Some(c) if c.item == out.item && c.damage == out.damage => {
                                        let add = out.count.min(max - c.count);
                                        c.count += add;
                                        slots[i] = if out.count > add { Some(ItemStack { count: out.count - add, ..out }) } else { None };
                                    }
                                    _ => slots[i] = Some(out),
                                }
                            }
                        }
                    } else if mode == 1 {
                        // Shift-click: to wherever it belongs.
                        if let Some(stack) = slots[i].take() {
                            let name = stack.item_name();
                            let in_player = everyone.contains(&i);
                            let range: Vec<usize> = match layout {
                                Layout::Box if !in_player => back_to_player.clone(),
                                Layout::Box => (0..own).collect(),
                                Layout::Furnace if !in_player => back_to_player.clone(),
                                Layout::Loom if !in_player => back_to_player.clone(),
                                Layout::Loom if name.ends_with("_banner") => vec![0],
                                Layout::Loom if name.ends_with("_dye") => vec![1],
                                Layout::Loom if name.ends_with("_banner_pattern") => vec![2],
                                Layout::Furnace if crate::crafting::cook(kind, stack.item).is_some() => vec![0],
                                Layout::Furnace if survival::fuel(name) > 0 => vec![1],
                                Layout::Player if in_player && survival::armour_slot(name).map_or(false, |a| slots[a].is_none()) => {
                                    vec![survival::armour_slot(name).unwrap_or(5)]
                                }
                                _ if !in_player => everyone.clone(),
                                _ if hotbar.contains(&i) => main.clone(),
                                _ => hotbar.clone(),
                            };
                            slots[i] = move_into(slots, stack, &range);
                        }
                    } else if mode == 2 {
                        // Swap with a hotbar slot.
                        if let Some(&h) = hotbar.get(button as usize) {
                            let a = slots[i].clone();
                            let b = slots[h].clone();
                            let ok_a = b.as_ref().map_or(true, |s| accepts(i, s.item_name()));
                            if ok_a && Some(i) != output {
                                slots[i] = b;
                                slots[h] = a;
                            }
                        }
                    } else if mode == 4 {
                        // Throwing it out of the window.
                        if let Some(s) = slots[i].take() {
                            if button == 1 || s.count == 1 {
                                dropped.push(s);
                            } else {
                                dropped.push(ItemStack { count: 1, ..s.clone() });
                                slots[i] = Some(ItemStack { count: s.count - 1, ..s });
                            }
                            if Some(i) == output && crafts {
                                take_once(slots);
                            }
                        }
                    } else if mode == 0 {
                        let here = slots[i].take();
                        let fits = carried.as_ref().map_or(true, |c| accepts(i, c.item_name()));
                        match (carried.take(), here) {
                            (Some(c), here) if !fits => {
                                slots[i] = here;
                                carried = Some(c);
                            }
                            (Some(c), Some(h)) if c.item == h.item && c.damage == h.damage && c.patterns == h.patterns => {
                                let max = survival::max_stack(h.item_name());
                                let mut h = h;
                                let add = if button == 1 { 1 } else { c.count }.min((max - h.count).max(0));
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
                                if creative && layout == Layout::Player && !grid.contains(&i) && !(5..9).contains(&i) {
                                    slots[i] = here.clone();
                                }
                                carried = here;
                            }
                        }
                    }
                    craft(slots);
                    // A container keeps what's in its slots.
                    if matches!(layout, Layout::Box | Layout::Furnace) {
                        if let (Some(keys), Ok(mut boxes)) = (open_box.as_ref(), self.containers.lock()) {
                            let mut at = 0;
                            for key in keys {
                                if let Some(c) = boxes.get_mut(key) {
                                    for j in 0..c.slots.len() {
                                        if at + j < own {
                                            c.slots[j] = slots[at + j].clone();
                                        }
                                    }
                                    at += c.slots.len();
                                }
                            }
                        }
                        self.dirty.store(true, Ordering::SeqCst);
                    }
                }
                inv.carried = carried;
                if layout == Layout::Loom {
                    if let Some(w) = inv.open.as_mut() {
                        loom_update(w);
                    }
                }
                if inv.open.is_some() {
                    inv.mirror_from_open();
                }
            }
        }
        if !dropped.is_empty() {
            let (px, py, pz, yaw, pitch) = game.player.lock().map(|p| (p.x, p.y + 1.3, p.z, p.yaw, p.pitch)).unwrap_or_default();
            for s in dropped {
                self.drop_item(game, s, (px, py, pz), Some((yaw, pitch)), 40);
            }
        }
    }

    /// Furnaces burn and cook, a tick at a time.
    fn tick_furnaces(&self, game: &Game, tick: u64) {
        let open = self.open_box.lock().ok().and_then(|o| o.clone()).filter(|v| v.len() == 1).map(|v| v[0]);
        let mut lit_changes = Vec::new();
        let mut open_update: Option<(Container, bool)> = None;
        {
            let Ok(mut boxes) = self.containers.lock() else { return };
            for (pos, c) in boxes.iter_mut() {
                let Some(kind) = cook_kind(c.menu) else { continue };
                if c.slots.len() < 3 {
                    continue;
                }
                let was_lit = c.burn > 0;
                let before = (c.slots[0].as_ref().map(|s| s.count), c.slots[1].as_ref().map(|s| s.count), c.slots[2].as_ref().map(|s| s.count));
                let recipe = c.slots[0].as_ref().and_then(|s| crate::crafting::cook(kind, s.item));
                let room = recipe.map_or(false, |((out, n), _)| match &c.slots[2] {
                    None => true,
                    Some(o) => o.item == out && o.count + n <= survival::max_stack(o.item_name()),
                });
                if c.burn > 0 {
                    c.burn -= 1;
                }
                if c.burn == 0 && room {
                    let fuel = c.slots[1].as_ref().map(|s| survival::fuel(s.item_name())).unwrap_or(0);
                    if fuel > 0 {
                        let t = if kind == 0 { fuel } else { fuel / 2 };
                        c.burn = t;
                        c.burn_total = t;
                        let lava = c.slots[1].as_ref().map_or(false, |s| s.item_name() == "lava_bucket");
                        if lava {
                            c.slots[1] = item_id("bucket").map(|b| survival::stack(b, 1));
                        } else if let Some(s) = c.slots[1].as_mut() {
                            s.count -= 1;
                            if s.count <= 0 {
                                c.slots[1] = None;
                            }
                        }
                    }
                }
                if c.burn > 0 && room {
                    let ((out, n), time) = recipe.unwrap_or(((0, 0), 200));
                    c.cook_total = time;
                    c.cook += 1;
                    if c.cook >= time {
                        c.cook = 0;
                        if let Some(s) = c.slots[0].as_mut() {
                            s.count -= 1;
                            if s.count <= 0 {
                                c.slots[0] = None;
                            }
                        }
                        match c.slots[2].as_mut() {
                            Some(o) => o.count += n,
                            None => c.slots[2] = Some(survival::stack(out, n)),
                        }
                    }
                } else if c.cook > 0 {
                    c.cook = if c.burn > 0 { 0 } else { (c.cook - 2).max(0) };
                }
                let lit = c.burn > 0;
                if lit != was_lit {
                    lit_changes.push((*pos, lit));
                }
                let after = (c.slots[0].as_ref().map(|s| s.count), c.slots[1].as_ref().map(|s| s.count), c.slots[2].as_ref().map(|s| s.count));
                if open == Some(*pos) && (before != after || lit || c.cook > 0 || lit != was_lit) {
                    open_update = Some((c.clone(), before != after));
                }
            }
        }
        for ((x, y, z), lit) in lit_changes {
            let Some(state) = game.world.lock().ok().and_then(|w| w.block(x, y, z)) else { continue };
            if let Some(s) = with_prop(state, "lit", if lit { "true" } else { "false" }) {
                if s != state {
                    game.set_block(x, y, z, s);
                    self.record(x, y, z, s);
                }
            }
        }
        if let Some((c, changed)) = open_update {
            if changed || tick % 4 == 0 {
                if let Ok(mut inv) = game.inventory.lock() {
                    if let Some(w) = inv.open.as_mut().filter(|w| w.id == BOX) {
                        for (i, s) in c.slots.iter().enumerate() {
                            w.slots[i] = s.clone();
                        }
                        w.data = [c.burn, c.burn_total, c.cook, c.cook_total];
                    }
                }
                game.emit_inventory();
            }
            if changed {
                self.dirty.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Items on the ground fall, get picked up, and in time disappear.
    fn tick_drops(&self, game: &Game, px: f64, py: f64, pz: f64) {
        let dead = self.dead.load(Ordering::SeqCst);
        let mut picked = Vec::new();
        let mut gone = Vec::new();
        {
            let Ok(world) = game.world.lock() else { return };
            let Ok(mut drops) = self.drops.lock() else { return };
            if drops.is_empty() {
                return;
            }
            for (id, d) in drops.iter_mut() {
                d.age += 1;
                d.delay = d.delay.saturating_sub(1);
                if world.is_loaded(d.body.x.floor() as i32, d.body.z.floor() as i32) {
                    // Slide to a stop on the ground.
                    let before = (d.body.vx, d.body.vz);
                    d.body.tick(&world, Input::default());
                    if d.body.on_ground {
                        d.body.vx = before.0 * 0.5;
                        d.body.vz = before.1 * 0.5;
                    }
                }
                let near = (d.body.x - px).abs() < 1.2 && (d.body.z - pz).abs() < 1.2 && (d.body.y - py) > -1.0 && (d.body.y - py) < 2.2;
                if d.age > 6000 || d.body.y < (terrain::MIN_Y - 64) as f64 {
                    gone.push(*id);
                } else if d.delay == 0 && near && !dead {
                    picked.push(*id);
                }
            }
            if let Ok(mut es) = game.entities.lock() {
                for (id, d) in drops.iter() {
                    if let Some(e) = es.list.get_mut(id) {
                        e.target = [d.body.x, d.body.y, d.body.z];
                    }
                }
            }
        }
        for id in gone {
            self.drops.lock().ok().and_then(|mut d| d.remove(&id));
            if let Ok(mut es) = game.entities.lock() {
                es.list.remove(&id);
            }
        }
        for id in picked {
            let Some(mut d) = self.drops.lock().ok().and_then(|mut d| d.remove(&id)) else { continue };
            match self.give_stack(game, d.stack.clone()) {
                None => {
                    if let Ok(mut es) = game.entities.lock() {
                        es.list.remove(&id);
                    }
                    sound::play("entity.item.pickup", 0.2, 1.4 + self.roll() as f32 * 0.4);
                }
                Some(left) => {
                    // Full: it stays where it is.
                    d.stack = left;
                    d.delay = 20;
                    if let Ok(mut drops) = self.drops.lock() {
                        drops.insert(id, d);
                    }
                }
            }
        }
    }

    /// Hunger, tiredness from moving, lava.
    fn tick_body(&self, game: &Game, tick: u64) {
        let (x, y, z, on_ground, sprinting, in_water, in_lava, vy) =
            game.player.lock().map(|p| (p.x, p.y, p.z, p.on_ground, p.sprinting, p.in_water, p.in_lava, p.vy)).unwrap_or_default();
        let last = self.moved.lock().ok().and_then(|mut m| m.replace((x, z, on_ground)));
        if let (Some((lx, lz, was_ground)), Ok(mut h)) = (last, self.hunger.lock()) {
            let d = ((x - lx).powi(2) + (z - lz).powi(2)).sqrt().min(2.0) as f32;
            if in_water {
                h.exhaust(0.01 * d);
            } else if sprinting {
                h.exhaust(0.1 * d);
            }
            if was_ground && !on_ground && vy > 0.0 && !in_water {
                h.exhaust(if sprinting { 0.2 } else { 0.05 });
            }
        }
        let health = self.health.lock().map(|h| *h).unwrap_or(20.0);
        let (before, result, food) = {
            let Ok(mut h) = self.hunger.lock() else { return };
            let before = h.food;
            let r = h.tick(health);
            (before, r, h.food)
        };
        if let Ok(mut p) = game.player.lock() {
            p.tired = food <= 6;
        }
        match result {
            survival::HungerTick::Heal(n) => self.set_health(game, health + n),
            survival::HungerTick::Starve => self.hurt_player(game, 1.0, survival::Cause::Starve),
            survival::HungerTick::Nothing => {}
        }
        if before != food {
            self.emit_health();
        }
        if in_lava && tick % 10 == 0 {
            self.hurt_player(game, 4.0, survival::Cause::Lava);
        }
        // Breath: runs out with the head underwater.
        let eye = game.world.lock().ok().and_then(|w| w.block(x.floor() as i32, (y + 1.62).floor() as i32, z.floor() as i32)).unwrap_or(0);
        if eye != 0 && shape(eye) == Shape::Water {
            let air = self.air.fetch_sub(1, Ordering::SeqCst) - 1;
            if air <= -20 {
                self.air.store(0, Ordering::SeqCst);
                self.hurt_player(game, 2.0, survival::Cause::Drown);
            }
        } else {
            let air = self.air.load(Ordering::SeqCst);
            self.air.store((air.max(0) + 4).min(300), Ordering::SeqCst);
        }
        self.tick_eating(game, tick);
    }

    // ------------------------------------------------------------ mobs

    fn attack(&self, game: &Game, id: i32) {
        let (px, py, pz) = game.player.lock().map(|p| (p.x, p.y, p.z)).unwrap_or_default();
        let weapon = game.held_item().unwrap_or_default();
        let damage = weapon_damage(&weapon);
        let mut killed = None;
        let mut hit = false;
        if let Ok(mut mobs) = self.mobs.lock() {
            let Some(m) = mobs.get_mut(&id) else { return };
            if m.hurt > 0 {
                return;
            }
            m.health -= damage;
            m.hurt = 10;
            hit = true;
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
        if hit && self.survival {
            if survival::max_damage(&weapon) > 0 {
                self.wear_held(game, if weapon.ends_with("_sword") { 1 } else { 2 });
            }
            if let Ok(mut h) = self.hunger.lock() {
                h.exhaust(0.1);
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
                    if let (true, Some(it)) = (n > 0, item_id(item)) {
                        self.drop_item(game, survival::stack(it, n), (m.body.x, m.body.y + 0.5, m.body.z), None, 10);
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
        let dead = self.dead.load(Ordering::SeqCst);
        if survival && !dead {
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
                    self.hurt_player(game, fall.ceil() as f32, survival::Cause::Fall);
                }
            }
            if py < (terrain::MIN_Y - 64) as f64 && tick % 10 == 0 {
                self.hurt_player(game, 4.0, survival::Cause::Void);
            }
            self.tick_body(game, tick);
        }
        self.tick_furnaces(game, tick);
        self.tick_drops(game, px, py, pz);
        let daylight = game.daylight();
        let night = daylight < 0.45;
        if tick % 20 == 0 {
            self.try_spawn(game, px, pz, night);
        }

        // Mobs think and move.
        let mut explode = Vec::new();
        let mut hits = 0.0f32;
        let mut hitter = "zombie";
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
                let chasing = m.hostile && survival && !dead && dist < 16.0 && dy.abs() < 6.0;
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
                        hitter = m.kind;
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
            self.hurt_player(game, hits, survival::Cause::Mob(hitter));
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
            self.hurt_player(game, ((1.0 - d / 7.0) * 22.0) as f32, survival::Cause::Explosion);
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
            self.spill(game, x, y, z);
            self.forget_sign(game, x, y, z);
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
    let (yaw, pitch) = game.player.lock().map(|p| (p.yaw, p.pitch)).unwrap_or((0.0, 0.0));
    // 16 steps, facing back at the player (signs, banners, heads).
    let rotation = ((((yaw + 180.0) * 16.0 / 360.0) + 0.5).floor() as i32).rem_euclid(16).to_string();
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
        "furnace" | "blast_furnace" | "smoker" | "chest" | "trapped_chest" | "ender_chest" | "carved_pumpkin" | "jack_o_lantern" | "barrel"
        | "dispenser" | "dropper" | "loom" | "stonecutter" | "lectern" | "beehive" | "bee_nest" => {
            if matches!(item, "barrel" | "dispenser" | "dropper") && pitch.abs() > 45.0 {
                state_of(item, &[("facing", if pitch > 0.0 { "up" } else { "down" })])
            } else {
                state_of(item, &[("facing", opposite)])
            }
        }
        n if n.ends_with("_door") || n.ends_with("_bed") || n.ends_with("_fence_gate") => state_of(n, &[("facing", facing)]),
        n if n.ends_with("_trapdoor") => {
            let top = face == Dir::Down || (face != Dir::Up && cursor_y > 0.5);
            state_of(n, &[("facing", opposite), ("half", if top { "top" } else { "bottom" })])
        }
        // Signs, banners and heads stand on the ground (turned to face the
        // player) or go on the wall.
        n if n.ends_with("_sign") || n.ends_with("_banner") || n.ends_with("_skull") || n.ends_with("_head") => {
            let hanging = n.ends_with("_hanging_sign");
            let side = match face {
                Dir::North => Some("north"),
                Dir::South => Some("south"),
                Dir::West => Some("west"),
                Dir::East => Some("east"),
                _ => None,
            };
            match (face, side) {
                (_, Some(f)) => {
                    let wall = if hanging {
                        n.replace("_hanging_sign", "_wall_hanging_sign")
                    } else if let Some(w) = n.strip_suffix("_sign") {
                        format!("{w}_wall_sign")
                    } else if let Some(w) = n.strip_suffix("_banner") {
                        format!("{w}_wall_banner")
                    } else if let Some(w) = n.strip_suffix("_skull") {
                        format!("{w}_wall_skull")
                    } else {
                        format!("{}_wall_head", n.trim_end_matches("_head"))
                    };
                    // A hanging sign on a wall runs along it.
                    let f = if hanging {
                        match f {
                            "north" | "south" => "east",
                            _ => "north",
                        }
                    } else {
                        f
                    };
                    state_of(&wall, &[("facing", f)])
                }
                (Dir::Up, _) if !hanging => state_of(n, &[("rotation", &rotation)]),
                (Dir::Down, _) if hanging => state_of(n, &[("rotation", &rotation)]),
                _ => None,
            }
        }
        n => state_of(n, &[]),
    }
}

static LOCAL: Mutex<Option<(Arc<LocalWorld>, Arc<Game>)>> = Mutex::new(None);

static WORLDS_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

fn worlds_dir() -> Option<PathBuf> {
    if let Some(d) = WORLDS_DIR.lock().ok().and_then(|d| d.clone()) {
        return Some(d);
    }
    crate::assets::data_dir().map(|d| d.join("worlds"))
}

/// Keeps worlds in `dir` from now on, moving any from the old place.
pub fn set_worlds_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    if let Some(old) = crate::assets::data_dir().map(|d| d.join("worlds")) {
        if old != dir {
            if let Ok(entries) = std::fs::read_dir(&old) {
                for e in entries.flatten() {
                    let target = dir.join(e.file_name());
                    if !target.exists() {
                        let _ = std::fs::rename(e.path(), &target);
                    }
                }
            }
            let _ = std::fs::remove_dir(&old);
        }
    }
    if let Ok(mut d) = WORLDS_DIR.lock() {
        *d = Some(dir);
    }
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
    let mut hunger = survival::Hunger::default();
    let mut time = 1000i64;
    let mut bed = None;
    let mut items: Vec<(usize, String, i32, i32, Vec<(String, String)>)> = Vec::new();
    let mut boxes: HashMap<(i32, i32, i32), Container> = HashMap::new();
    let mut signs: HashMap<(i32, i32, i32), [String; 4]> = HashMap::new();
    let mut loot: HashMap<(i32, i32, i32), String> = HashMap::new();
    let mut banners: HashMap<(i32, i32, i32), Vec<(String, String)>> = HashMap::new();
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
        } else if let Some(v) = l.strip_prefix("food ") {
            let p: Vec<&str> = v.split_whitespace().collect();
            hunger.food = p.first().and_then(|x| x.parse().ok()).unwrap_or(20);
            hunger.saturation = p.get(1).and_then(|x| x.parse().ok()).unwrap_or(5.0);
        } else if let Some(v) = l.strip_prefix("time ") {
            time = v.trim().parse().unwrap_or(1000);
        } else if let Some(v) = l.strip_prefix("bed ") {
            let p: Vec<i32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if p.len() == 3 {
                bed = Some((p[0], p[1], p[2]));
            }
        } else if let Some(v) = l.strip_prefix("item ") {
            let p: Vec<&str> = v.split_whitespace().collect();
            if p.len() >= 3 {
                if let (Ok(i), Ok(n)) = (p[0].parse(), p[2].parse()) {
                    let damage = p.get(3).and_then(|d| d.parse().ok()).unwrap_or(0);
                    items.push((i, p[1].to_string(), n, damage, p.get(4).map(|t| parse_patterns(t)).unwrap_or_default()));
                }
            }
        } else if let Some(v) = l.strip_prefix("box ") {
            let p: Vec<&str> = v.split_whitespace().collect();
            if p.len() >= 8 {
                let pos: Vec<i32> = p[0..3].iter().filter_map(|x| x.parse().ok()).collect();
                let menu = ["generic_9x3", "furnace", "blast_furnace", "smoker", "generic_3x3", "hopper"].into_iter().find(|m| *m == p[3]);
                if let (3, Some(menu)) = (pos.len(), menu) {
                    let mut c = Container::new(menu);
                    let n: Vec<i32> = p[4..8].iter().map(|x| x.parse().unwrap_or(0)).collect();
                    (c.burn, c.burn_total, c.cook, c.cook_total) = (n[0], n[1], n[2], n[3]);
                    boxes.insert((pos[0], pos[1], pos[2]), c);
                }
            }
        } else if let Some(v) = l.strip_prefix("banner ") {
            let p: Vec<&str> = v.split_whitespace().collect();
            if p.len() >= 4 {
                if let (Ok(x), Ok(y), Ok(z)) = (p[0].parse(), p[1].parse(), p[2].parse()) {
                    banners.insert((x, y, z), parse_patterns(p[3]));
                }
            }
        } else if let Some(v) = l.strip_prefix("loot ") {
            let p: Vec<&str> = v.split_whitespace().collect();
            if p.len() == 4 {
                if let (Ok(x), Ok(y), Ok(z)) = (p[0].parse(), p[1].parse(), p[2].parse()) {
                    loot.insert((x, y, z), p[3].to_string());
                }
            }
        } else if let Some(v) = l.strip_prefix("sign ") {
            let mut parts = v.splitn(4, ' ');
            let pos: Vec<i32> = (0..3).filter_map(|_| parts.next().and_then(|x| x.parse().ok())).collect();
            if pos.len() == 3 {
                let text: Vec<String> = parts.next().unwrap_or("").split('\u{1f}').map(unescape).collect();
                let mut lines: [String; 4] = Default::default();
                for (i, t) in text.into_iter().take(4).enumerate() {
                    lines[i] = t;
                }
                signs.insert((pos[0], pos[1], pos[2]), lines);
            }
        } else if let Some(v) = l.strip_prefix("slot ") {
            let p: Vec<&str> = v.split_whitespace().collect();
            if p.len() >= 6 {
                let n: Vec<i32> = [0, 1, 2, 3, 5].iter().map(|&k| p[k].parse().unwrap_or(-1)).collect();
                let damage = p.get(6).and_then(|d| d.parse().ok()).unwrap_or(0);
                let patterns = p.get(7).map(|t| parse_patterns(t)).unwrap_or_default();
                if let (Some(c), Some(item)) = (boxes.get_mut(&(n[0], n[1], n[2])), item_id(p[4])) {
                    if let Some(slot) = c.slots.get_mut(n[3].max(0) as usize) {
                        *slot = Some(ItemStack { damage, patterns, ..survival::stack(item, n[4].max(1)) });
                    }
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
        bed: Mutex::new(bed),
        edits: Mutex::new(edits),
        loaded: Mutex::new(HashSet::new()),
        running: AtomicBool::new(true),
        dirty: AtomicBool::new(is_new),
        relight: Mutex::new(HashSet::new()),
        health: Mutex::new(health.max(1.0)),
        hunger: Mutex::new(hunger),
        cause: Mutex::new(survival::Cause::Generic),
        dead: AtomicBool::new(false),
        eating: Mutex::new(None),
        moved: Mutex::new(None),
        air: AtomicI32::new(300),
        used_block: AtomicBool::new(false),
        fall_start: Mutex::new(None),
        mobs: Mutex::new(HashMap::new()),
        drops: Mutex::new(HashMap::new()),
        containers: Mutex::new(boxes),
        signs: Mutex::new(signs),
        loot: Mutex::new(loot),
        banners: Mutex::new(banners),
        open_box: Mutex::new(None),
        next_id: AtomicI32::new(1_000_000),
        dice: Mutex::new(Dice(seed | 1)),
        gen: Mutex::new(gen),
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
    game.set_day_time(time, 1.0);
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
                    inv.player[slot] = Some(survival::stack(item, survival::max_stack(name)));
                }
            }
        }
        for (i, name, n, damage, patterns) in &items {
            if let (true, Some(item)) = (*i < inv.player.len(), item_id(name)) {
                inv.player[*i] = Some(ItemStack { damage: *damage, patterns: patterns.clone(), ..survival::stack(item, *n) });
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
    emit(Event::Health { health: health.max(1.0), food: hunger.food });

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
            let workers = thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(2, 6);
            let missing: Vec<(i32, i32)> = {
                let loaded = world.loaded.lock().map(|l| l.clone()).unwrap_or_default();
                wanted.into_iter().filter(|c| !loaded.contains(c)).take(workers).collect()
            };
            // Make the chunks on several threads at once (the slow part).
            type Made = (Vec<Option<crate::world::chunk::Section>>, Option<crate::world::chunk::LightData>, Vec<((i32, i32, i32), String)>);
            let gen = world.gen();
            let made: Vec<Made> = match &gen {
                Some(g) => thread::scope(|scope| {
                    let jobs: Vec<_> = missing.iter().map(|&(cx, cz)| scope.spawn(move || g.generate_with_loot(cx, cz))).collect();
                    jobs.into_iter().map(|j| j.join().map(|(s, l)| (s, None, l)).unwrap_or_else(|_| (Vec::new(), None, Vec::new()))).collect()
                }),
                None => missing.iter().map(|&(cx, cz)| {
                    let (s, l) = terrain::generate(world.seed, cx, cz);
                    (s, Some(l), Vec::new())
                }).collect(),
            };
            for ((cx, cz), (sections, light0, chests)) in missing.iter().zip(made) {
                game.load_chunk(*cx, *cz, sections, light0);
                if !chests.is_empty() {
                    let opened = world.containers.lock().map(|c| c.keys().copied().collect::<HashSet<_>>()).unwrap_or_default();
                    let edited = world.edits.lock().map(|e| e.keys().copied().collect::<HashSet<_>>()).unwrap_or_default();
                    if let Ok(mut l) = world.loot.lock() {
                        for (pos, table) in chests {
                            if !opened.contains(&pos) && !edited.contains(&pos) {
                                l.entry(pos).or_insert(table);
                            }
                        }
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
                let writing: Vec<((i32, i32, i32), [String; 4])> = world
                    .signs
                    .lock()
                    .map(|s| s.iter().filter(|((x, _, z), _)| (x >> 4, z >> 4) == (*cx, *cz)).map(|(k, v)| (*k, v.clone())).collect())
                    .unwrap_or_default();
                for ((x, y, z), lines) in writing {
                    game.set_text(x, y, z, Some(lines));
                }
                let flags: Vec<((i32, i32, i32), Vec<(String, String)>)> = world
                    .banners
                    .lock()
                    .map(|b| b.iter().filter(|((x, _, z), _)| (x >> 4, z >> 4) == (*cx, *cz)).map(|(k, v)| (*k, v.clone())).collect())
                    .unwrap_or_default();
                for ((x, y, z), layers) in flags {
                    game.set_banner(x, y, z, Some(layers_for_world(&layers)));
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

/// Patterns written as "stripe_top:red,cross:blue" ("-" for none).
fn patterns_text(p: &[(String, String)]) -> String {
    if p.is_empty() {
        "-".into()
    } else {
        p.iter().map(|(a, b)| format!("{a}:{b}")).collect::<Vec<_>>().join(",")
    }
}

fn parse_patterns(t: &str) -> Vec<(String, String)> {
    t.split(',').filter_map(|e| e.split_once(':')).map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn layers_for_world(p: &[(String, String)]) -> Vec<(String, [u8; 3])> {
    p.iter().map(|(a, b)| (a.clone(), crate::world::mesh::dye_colour(b))).collect()
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\u{1f}', " ")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The pattern picked in the loom.
pub fn loom_pick(pattern: String) {
    let Some((_world, game)) = LOCAL.lock().ok().and_then(|l| l.clone()) else { return };
    if let Ok(mut inv) = game.inventory.lock() {
        if let Some(w) = inv.open.as_mut().filter(|w| w.id == LOOM) {
            w.chosen = Some(pattern);
            loom_update(w);
        }
    }
    sound::play("ui.loom.select_pattern", 1.0, 1.0);
    game.emit_inventory();
}

/// A singleplayer world is open.
pub fn is_running() -> bool {
    LOCAL.lock().map(|l| l.is_some()).unwrap_or(false)
}

/// The words the player wrote on a sign.
pub fn sign_text(x: i32, y: i32, z: i32, lines: Vec<String>) {
    let Some((world, game)) = LOCAL.lock().ok().and_then(|l| l.clone()) else { return };
    let ok = game.world.lock().ok().and_then(|w| w.block(x, y, z)).map_or(false, |s| name_of(s).ends_with("_sign"));
    if !ok {
        return;
    }
    let mut out: [String; 4] = Default::default();
    for (i, l) in lines.into_iter().take(4).enumerate() {
        // About as much as fits across a sign.
        out[i] = l.replace(['\n', '\u{1f}'], " ").chars().take(24).collect();
    }
    if out.iter().all(|l| l.trim().is_empty()) {
        world.forget_sign(&game, x, y, z);
        return;
    }
    if let Ok(mut s) = world.signs.lock() {
        s.insert((x, y, z), out.clone());
    }
    game.set_text(x, y, z, Some(out));
    world.dirty.store(true, Ordering::SeqCst);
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
