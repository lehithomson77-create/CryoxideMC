//! Structures the game builds in code rather than from saved pieces:
//! desert pyramids, jungle temples, swamp huts and mineshafts. These are
//! OxideMC's own layouts, made to look and play like the game's (a hidden
//! treasure room, a trapped corridor, stilts, rails and supports).

use std::collections::HashMap;
use std::sync::Arc;

use super::rand::Xoroshiro;
use super::structure::{parse_state_string, Piece, Template};

/// Builds a template block by block; later blocks replace earlier ones.
struct Builder {
    loot: Vec<([i32; 3], String)>,
    blocks: HashMap<[i32; 3], u16>,
    states: HashMap<&'static str, u16>,
    size: [i32; 3],
}

impl Builder {
    fn new(size: [i32; 3]) -> Builder {
        Builder { loot: Vec::new(), blocks: HashMap::new(), states: HashMap::new(), size }
    }

    fn state(&mut self, s: &'static str) -> u16 {
        *self.states.entry(s).or_insert_with(|| if s == "air" { 0 } else { parse_state_string(s) })
    }

    fn set(&mut self, x: i32, y: i32, z: i32, s: &'static str) {
        if x < 0 || y < 0 || z < 0 || x >= self.size[0] || y >= self.size[1] || z >= self.size[2] {
            return;
        }
        let st = self.state(s);
        self.blocks.insert([x, y, z], st);
    }

    /// A chest filled from a loot table when first opened.
    fn chest(&mut self, x: i32, y: i32, z: i32, s: &'static str, table: &str) {
        self.set(x, y, z, s);
        self.loot.push(([x, y, z], format!("chests/{table}")));
    }

    fn fill(&mut self, a: [i32; 3], b: [i32; 3], s: &'static str) {
        for x in a[0].min(b[0])..=a[0].max(b[0]) {
            for y in a[1].min(b[1])..=a[1].max(b[1]) {
                for z in a[2].min(b[2])..=a[2].max(b[2]) {
                    self.set(x, y, z, s);
                }
            }
        }
    }

    /// The walls of a box (not top or bottom).
    fn walls(&mut self, a: [i32; 3], b: [i32; 3], s: &'static str) {
        for y in a[1]..=b[1] {
            for x in a[0]..=b[0] {
                self.set(x, y, a[2], s);
                self.set(x, y, b[2], s);
            }
            for z in a[2]..=b[2] {
                self.set(a[0], y, z, s);
                self.set(b[0], y, z, s);
            }
        }
    }

    fn done(self) -> Arc<Template> {
        let mut blocks: Vec<([i32; 3], u16)> = self.blocks.into_iter().collect();
        // Bottom up, so supports go in before what stands on them.
        blocks.sort_by_key(|(p, _)| (p[1], p[0], p[2]));
        Arc::new(Template { size: self.size, blocks, jigsaws: Vec::new(), loot: self.loot })
    }
}

/// A desert pyramid: a stepped sandstone pyramid with an entrance, a
/// patterned floor and a treasure room below, guarded by a pressure plate
/// over TNT. Returns the template and how far below the floor its bottom is.
pub fn desert_pyramid() -> (Arc<Template>, i32) {
    const FLOOR: i32 = 14;
    let mut b = Builder::new([21, FLOOR + 12, 21]);
    // Foundation under the whole footprint.
    b.fill([0, FLOOR - 4, 0], [20, FLOOR, 20], "sandstone");
    // The stepped body: hollow rings growing smaller going up.
    for step in 0..10 {
        let y = FLOOR + 1 + step;
        let (lo, hi) = (step, 20 - step);
        b.walls([lo, y, lo], [hi, y, hi], if step % 3 == 2 { "cut_sandstone" } else { "sandstone" });
        b.fill([lo + 1, y, lo + 1], [hi - 1, y, hi - 1], "air");
    }
    b.fill([9, FLOOR + 11, 9], [11, FLOOR + 11, 11], "sandstone");
    // The way in, at the front (north before turning).
    for step in 0..4 {
        b.fill([9, FLOOR + 1, step], [11, FLOOR + 3, step], "air");
    }
    b.set(9, FLOOR + 4, 0, "chiseled_sandstone");
    b.set(11, FLOOR + 4, 0, "chiseled_sandstone");
    b.fill([8, FLOOR + 1, 0], [8, FLOOR + 4, 0], "cut_sandstone");
    b.fill([12, FLOOR + 1, 0], [12, FLOOR + 4, 0], "cut_sandstone");
    // Orange cross and a blue heart on the floor.
    for d in -2..=2 {
        b.set(10 + d, FLOOR, 10, "orange_terracotta");
        b.set(10, FLOOR, 10 + d, "orange_terracotta");
    }
    for (dx, dz) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
        b.set(10 + dx, FLOOR, 10 + dz, "orange_terracotta");
    }
    b.set(10, FLOOR, 10, "blue_terracotta");
    // A hole down through the middle to the treasure room.
    b.fill([10, 3, 10], [10, FLOOR, 10], "air");
    // The treasure room: chests on each side, a pressure plate over TNT.
    b.fill([6, 0, 6], [14, 6, 14], "sandstone");
    b.fill([7, 2, 7], [13, 5, 13], "air");
    b.fill([8, 1, 8], [12, 1, 12], "sandstone");
    b.fill([9, 0, 9], [11, 0, 11], "tnt");
    b.set(10, 2, 10, "stone_pressure_plate");
    b.set(10, 1, 10, "tnt");
    b.chest(10, 2, 7, "chest[facing=south]", "desert_pyramid");
    b.chest(10, 2, 13, "chest[facing=north]", "desert_pyramid");
    b.chest(7, 2, 10, "chest[facing=east]", "desert_pyramid");
    b.chest(13, 2, 10, "chest[facing=west]", "desert_pyramid");
    for (x, z) in [(7, 7), (13, 7), (7, 13), (13, 13)] {
        b.fill([x, 2, z], [x, 5, z], "cut_sandstone");
    }
    (b.done(), FLOOR)
}

/// A jungle temple: a mossy cobblestone temple on three levels, with a
/// tripwire trap in the corridor and a chest at the back.
pub fn jungle_temple(r: &mut Xoroshiro) -> Arc<Template> {
    let mut b = Builder::new([12, 14, 15]);
    let stone = |r: &mut Xoroshiro| if r.next_float() < 0.4 { "mossy_cobblestone" } else { "cobblestone" };
    // Base and lower walls.
    for x in 0..12 {
        for z in 0..15 {
            let s = stone(r);
            b.set(x, 0, z, s);
        }
    }
    for y in 1..=9 {
        for x in 0..12 {
            for z in 0..15 {
                let edge = x == 0 || x == 11 || z == 0 || z == 14;
                if edge {
                    let s = stone(r);
                    b.set(x, y, z, s);
                } else {
                    b.set(x, y, z, "air");
                }
            }
        }
    }
    // Middle floor and the upper storey, set back.
    for x in 1..11 {
        for z in 1..14 {
            let s = stone(r);
            b.set(x, 4, z, s);
        }
    }
    for x in 2..10 {
        for z in 2..13 {
            let s = stone(r);
            b.set(x, 10, z, s);
            if x == 2 || x == 9 || z == 2 || z == 12 {
                for y in 11..=12 {
                    let s = stone(r);
                    b.set(x, y, z, s);
                }
            }
        }
    }
    for x in 3..9 {
        for z in 3..12 {
            let s = stone(r);
            b.set(x, 13, z, s);
        }
    }
    // Doorways at the front (north before turning) on both levels.
    b.fill([5, 1, 0], [6, 3, 0], "air");
    b.fill([5, 5, 0], [6, 7, 0], "air");
    b.fill([5, 11, 2], [6, 12, 2], "air");
    // Stairs up inside.
    for i in 0..3 {
        b.set(2 + i, 1 + i, 10, "cobblestone_stairs[facing=east]");
    }
    b.fill([5, 4, 9], [6, 4, 11], "air");
    // Windows.
    for z in [4, 7, 10] {
        b.set(0, 6, z, "air");
        b.set(11, 6, z, "air");
    }
    // The trap: a tripwire across the corridor, dispensers in the wall.
    b.set(1, 1, 6, "tripwire_hook[facing=east]");
    b.set(10, 1, 6, "tripwire_hook[facing=west]");
    for x in 2..10 {
        b.set(x, 1, 6, "tripwire[east=true,west=true]");
    }
    b.chest(0, 2, 8, "dispenser[facing=east]", "jungle_temple_dispenser");
    b.chest(11, 2, 8, "dispenser[facing=west]", "jungle_temple_dispenser");
    // The treasure, and the levers puzzle beside it.
    b.chest(5, 1, 13, "chest[facing=north]", "jungle_temple");
    b.chest(7, 5, 13, "chest[facing=north]", "jungle_temple");
    for x in [3, 4, 5] {
        b.set(x, 6, 13, "lever[face=wall,facing=north]");
    }
    b.set(5, 5, 13, "chiseled_stone_bricks");
    b.done()
}

/// A swamp hut: a spruce hut on oak stilts, with a cauldron, a table and a
/// potted mushroom. Returns the template and how high its floor sits.
pub fn swamp_hut() -> (Arc<Template>, i32) {
    const FLOOR: i32 = 3;
    let mut b = Builder::new([7, FLOOR + 6, 9]);
    // Stilts at the corners (and under the porch).
    for (x, z) in [(1, 2), (5, 2), (1, 7), (5, 7)] {
        b.fill([x, 0, z], [x, FLOOR - 1, z], "oak_log[axis=y]");
    }
    // Floor and porch.
    b.fill([1, FLOOR, 1], [5, FLOOR, 7], "spruce_planks");
    b.fill([1, FLOOR + 1, 2], [5, FLOOR + 3, 7], "spruce_planks");
    b.fill([2, FLOOR + 1, 3], [4, FLOOR + 3, 6], "air");
    // Door and windows.
    b.fill([3, FLOOR + 1, 2], [3, FLOOR + 2, 2], "air");
    b.set(1, FLOOR + 2, 4, "air");
    b.set(5, FLOOR + 2, 4, "air");
    b.set(3, FLOOR + 2, 7, "air");
    // Porch fence posts.
    b.fill([1, FLOOR + 1, 1], [1, FLOOR + 3, 1], "oak_fence");
    b.fill([5, FLOOR + 1, 1], [5, FLOOR + 3, 1], "oak_fence");
    // Roof: spruce stairs down both sides, a flat ridge.
    for z in 0..9 {
        b.set(0, FLOOR + 4, z, "spruce_stairs[facing=east]");
        b.set(6, FLOOR + 4, z, "spruce_stairs[facing=west]");
        for x in 1..6 {
            b.set(x, FLOOR + 4, z, "spruce_planks");
        }
        b.set(3, FLOOR + 5, z, "spruce_slab");
    }
    // Inside.
    b.set(2, FLOOR + 1, 6, "crafting_table");
    b.set(4, FLOOR + 1, 6, "cauldron");
    b.set(2, FLOOR + 1, 3, "potted_red_mushroom");
    (b.done(), FLOOR)
}

/// An abandoned mineshaft: a dirt room with corridors running out from it,
/// turning and branching, with supports, rails and cobwebs. Returns the
/// pieces, placed around (`x`, `y`, `z`).
pub fn mineshaft(x: i32, y: i32, z: i32, r: &mut Xoroshiro) -> Vec<Piece> {
    let mut pieces = Vec::new();
    // The central room.
    let mut room = Builder::new([9, 5, 9]);
    room.fill([0, 0, 0], [8, 0, 8], "dirt");
    room.fill([0, 1, 0], [8, 4, 8], "air");
    pieces.push(Piece { template: room.done(), origin: [x - 4, y - 1, z - 4], rot: 0, terrain: false, fill: false });
    let mut ends = vec![(x, y, z + 5, 0u8, 0u32), (x, y, z - 5, 2u8, 0u32), (x + 5, y, z, 3u8, 0u32), (x - 5, y, z, 1u8, 0u32)];
    let mut boxes: Vec<(i32, i32, i32, i32)> = vec![(x - 4, z - 4, x + 4, z + 4)];
    while let Some((cx, cy, cz, dir, depth)) = ends.pop() {
        if depth > 4 || pieces.len() > 40 {
            continue;
        }
        let len = 6 + r.next_int_bound(4) * 3;
        // dir 0: +z, 1: -x, 2: -z, 3: +x (a quarter turn each).
        let (dx, dz) = [(0, 1), (-1, 0), (0, -1), (1, 0)][dir as usize];
        let (ex, ez) = (cx + dx * (len - 1), cz + dz * (len - 1));
        let b = (cx.min(ex) - 1, cz.min(ez) - 1, cx.max(ex) + 1, cz.max(ez) + 1);
        if boxes.iter().any(|o| b.0 <= o.2 && b.2 >= o.0 && b.1 <= o.3 && b.3 >= o.1 && !(depth == 0 && o.0 == x - 4)) {
            continue;
        }
        boxes.push(b);
        // A corridor along +z, then turned into place.
        let mut c = Builder::new([3, 3, len]);
        c.fill([0, 0, 0], [2, 2, len - 1], "air");
        for i in 0..len {
            if i % 4 == 2 {
                c.set(0, 0, i, "oak_fence");
                c.set(0, 1, i, "oak_fence");
                c.set(2, 0, i, "oak_fence");
                c.set(2, 1, i, "oak_fence");
                c.fill([0, 2, i], [2, 2, i], "oak_planks");
                if r.next_float() < 0.3 {
                    c.set(1, 1, i, "wall_torch[facing=south]");
                }
            } else if r.next_float() < 0.7 {
                c.set(1, 0, i, "rail[shape=north_south]");
            }
            if r.next_float() < 0.06 {
                let side = r.next_int_bound(3);
                c.set(side, 2, i, "cobweb");
            }
            if i % 4 == 0 && r.next_float() < 0.04 {
                c.chest(2, 0, i, "chest[facing=west]", "abandoned_mineshaft");
            }
        }
        let (rot, origin) = match dir {
            0 => (0u8, [cx - 1, cy - 1, cz]),
            1 => (1u8, [cx, cy - 1, cz - 1]),
            2 => (2u8, [cx + 1, cy - 1, cz]),
            _ => (3u8, [cx, cy - 1, cz + 1]),
        };
        pieces.push(Piece { template: c.done(), origin, rot, terrain: false, fill: false });
        // Carry on, turn, or branch.
        let (nx, nz) = (ex + dx, ez + dz);
        let roll = r.next_float();
        if roll < 0.5 {
            ends.push((nx, cy, nz, dir, depth + 1));
        }
        for (go, turn) in [(roll > 0.3, (dir + 1) % 4), (roll > 0.7, (dir + 3) % 4)] {
            if go {
                let (tx, tz) = [(0, 1), (-1, 0), (0, -1), (1, 0)][turn as usize];
                ends.push((ex + tx * 2, cy, ez + tz * 2, turn, depth + 1));
            }
        }
    }
    pieces
}


/// Buried treasure: one chest a few blocks under the sand.
pub fn buried_treasure() -> Arc<Template> {
    let mut b = Builder::new([1, 1, 1]);
    b.chest(0, 0, 0, "chest[facing=north]", "buried_treasure");
    b.done()
}

fn brick(r: &mut Xoroshiro) -> &'static str {
    let f = r.next_float();
    if f < 0.2 {
        "mossy_stone_bricks"
    } else if f < 0.35 {
        "cracked_stone_bricks"
    } else {
        "stone_bricks"
    }
}

/// A stone brick room or corridor shell along +z: floor, walls, ceiling,
/// hollow inside, open at both ends.
fn hall(b: &mut Builder, w: i32, h: i32, len: i32, r: &mut Xoroshiro) {
    for z in 0..len {
        for x in 0..w {
            for y in 0..h {
                let edge = x == 0 || x == w - 1 || y == 0 || y == h - 1;
                if edge {
                    let s = brick(r);
                    b.set(x, y, z, s);
                } else {
                    b.set(x, y, z, "air");
                }
            }
        }
    }
}

/// A stronghold: stone brick corridors running out from a spiral stair,
/// with rooms along the way (a library, a fountain, prison cells,
/// crossings) and, at the far end of one branch, the portal room with its
/// twelve frames, lava pool and silverfish spawner.
pub fn stronghold(x: i32, y: i32, z: i32, r: &mut Xoroshiro) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let dirs = [(0, 1), (-1, 0), (0, -1), (1, 0)];
    let put = |pieces: &mut Vec<Piece>, t: Arc<Template>, (cx, cy, cz): (i32, i32, i32), dir: u8, w: i32| {
        // Templates run along +z, centred across on x = w / 2.
        let half = w / 2;
        let (rot, origin) = match dir {
            0 => (0u8, [cx - half, cy, cz]),
            1 => (1u8, [cx, cy, cz - half]),
            2 => (2u8, [cx + half, cy, cz]),
            _ => (3u8, [cx, cy, cz + half]),
        };
        pieces.push(Piece { template: t, origin, rot, terrain: false, fill: false });
    };
    // The starting stair room.
    let mut start = Builder::new([7, 9, 7]);
    hall(&mut start, 7, 9, 7, r);
    for i in 0..7 {
        let (sx, sz) = [(1, 1), (2, 1), (3, 1), (5, 2), (5, 4), (4, 5), (2, 5)][i];
        start.set(sx, 1 + i as i32, sz, "stone_brick_slab[type=bottom]");
    }
    pieces.push(Piece { template: start.done(), origin: [x - 3, y, z - 3], rot: 0, terrain: false, fill: false });
    let mut ends: Vec<((i32, i32, i32), u8, u32)> = (0..4u8).map(|d| ((x + dirs[d as usize].0 * 4, y, z + dirs[d as usize].1 * 4), d, 0)).collect();
    let mut boxes: Vec<(i32, i32, i32, i32)> = vec![(x - 3, z - 3, x + 3, z + 3)];
    let mut library = false;
    let mut portal = false;
    let mut steps = 0;
    while !ends.is_empty() && steps < 60 {
        steps += 1;
        // Deepest branch first, so the portal room ends up far away.
        ends.sort_by_key(|e| e.2);
        let (at, dir, depth) = ends.pop().unwrap();
        let (dx, dz) = dirs[dir as usize];
        let last = depth >= 5 || (!portal && ends.is_empty());
        let choice = if last && !portal { 9 } else { r.next_int_bound(9) };
        // What goes here: (template, length, width).
        let (t, len, w): (Arc<Template>, i32, i32) = match choice {
            9 => {
                portal = true;
                let mut b = Builder::new([11, 8, 16]);
                hall(&mut b, 11, 8, 16, r);
                b.fill([3, 1, 7], [7, 1, 11], "lava");
                b.fill([2, 1, 6], [8, 1, 6], "stone_bricks");
                b.fill([2, 1, 12], [8, 1, 12], "stone_bricks");
                b.fill([2, 1, 6], [2, 1, 12], "stone_bricks");
                b.fill([8, 1, 6], [8, 1, 12], "stone_bricks");
                // The frames round the pool, facing in.
                let eye = |r: &mut Xoroshiro| r.next_float() < 0.1;
                for x in 4..=6 {
                    let e = eye(r);
                    b.set(x, 2, 6, if e { "end_portal_frame[facing=south,eye=true]" } else { "end_portal_frame[facing=south,eye=false]" });
                    let e = eye(r);
                    b.set(x, 2, 12, if e { "end_portal_frame[facing=north,eye=true]" } else { "end_portal_frame[facing=north,eye=false]" });
                }
                for z in 8..=10 {
                    let e = eye(r);
                    b.set(2, 2, z, if e { "end_portal_frame[facing=east,eye=true]" } else { "end_portal_frame[facing=east,eye=false]" });
                    let e = eye(r);
                    b.set(8, 2, z, if e { "end_portal_frame[facing=west,eye=true]" } else { "end_portal_frame[facing=west,eye=false]" });
                }
                // Steps up to it, and the spawner on them.
                b.fill([4, 1, 2], [6, 1, 4], "stone_brick_stairs[facing=south]");
                b.set(5, 2, 4, "spawner");
                b.set(1, 3, 1, "wall_torch[facing=east]");
                b.set(9, 3, 1, "wall_torch[facing=west]");
                (b.done(), 16, 11)
            }
            0 if !library => {
                library = true;
                let mut b = Builder::new([14, 7, 15]);
                hall(&mut b, 14, 7, 15, r);
                for z in [2, 5, 9, 12] {
                    b.fill([1, 1, z], [4, 4, z], "bookshelf");
                    b.fill([9, 1, z], [12, 4, z], "bookshelf");
                }
                b.fill([5, 5, 1], [8, 5, 13], "cobweb");
                b.chest(6, 1, 13, "chest[facing=north]", "stronghold_library");
                b.set(7, 3, 13, "wall_torch[facing=north]");
                (b.done(), 15, 14)
            }
            1 => {
                // A fountain room.
                let mut b = Builder::new([11, 7, 11]);
                hall(&mut b, 11, 7, 11, r);
                b.fill([4, 1, 4], [6, 1, 6], "stone_bricks");
                b.set(5, 1, 5, "water");
                b.fill([5, 2, 5], [5, 4, 5], "stone_bricks");
                b.set(5, 5, 5, "water");
                (b.done(), 11, 11)
            }
            2 => {
                // Prison cells behind iron bars.
                let mut b = Builder::new([9, 5, 11]);
                hall(&mut b, 9, 5, 11, r);
                for z in [2, 5, 8] {
                    b.fill([1, 1, z], [2, 3, z], "iron_bars[east=true,west=true]");
                    b.fill([6, 1, z], [7, 3, z], "iron_bars[east=true,west=true]");
                }
                b.fill([3, 1, 1], [3, 3, 9], "iron_bars[north=true,south=true]");
                b.fill([5, 1, 1], [5, 3, 9], "iron_bars[north=true,south=true]");
                b.fill([3, 1, 4], [3, 2, 4], "air");
                b.fill([5, 1, 7], [5, 2, 7], "air");
                (b.done(), 11, 9)
            }
            3 => {
                // A storeroom with a chest.
                let mut b = Builder::new([7, 5, 7]);
                hall(&mut b, 7, 5, 7, r);
                b.chest(1, 1, 5, "chest[facing=east]", "stronghold_corridor");
                b.set(5, 2, 5, "wall_torch[facing=west]");
                (b.done(), 7, 7)
            }
            _ => {
                // A corridor, with doors at either end.
                let len = 5 + r.next_int_bound(4) * 2;
                let mut b = Builder::new([5, 5, len]);
                hall(&mut b, 5, 5, len, r);
                if r.next_float() < 0.5 {
                    b.fill([1, 1, 0], [3, 3, 0], "stone_bricks");
                    b.set(2, 1, 0, "oak_door[facing=south,half=lower]");
                    b.set(2, 2, 0, "oak_door[facing=south,half=upper]");
                }
                if r.next_float() < 0.3 {
                    b.set(1, 2, len / 2, "wall_torch[facing=east]");
                }
                (b.done(), len, 5)
            }
        };
        let (cx, cy, cz) = at;
        let (ex, ez) = (cx + dx * (len - 1), cz + dz * (len - 1));
        let half = w / 2;
        let (sx, sz) = (dz.abs() * half, dx.abs() * half);
        let bb = (cx.min(ex) - sx, cz.min(ez) - sz, cx.max(ex) + sx, cz.max(ez) + sz);
        if boxes.iter().any(|o| bb.0 <= o.2 && bb.2 >= o.0 && bb.1 <= o.3 && bb.3 >= o.1) {
            if choice == 9 {
                portal = false;
            }
            continue;
        }
        boxes.push(bb);
        put(&mut pieces, t, (cx, cy - 1, cz), dir, w);
        if choice == 9 {
            continue;
        }
        // Onward, and sometimes off to the sides.
        ends.push(((ex + dx, cy, ez + dz), dir, depth + 1));
        if r.next_float() < 0.4 {
            let turn = (dir + 1) % 4;
            let (tx, tz) = dirs[turn as usize];
            ends.push(((cx + dx * (len / 2) + tx * (half + 1), cy, cz + dz * (len / 2) + tz * (half + 1)), turn, depth + 1));
        }
        if r.next_float() < 0.4 {
            let turn = (dir + 3) % 4;
            let (tx, tz) = dirs[turn as usize];
            ends.push(((cx + dx * (len / 2) + tx * (half + 1), cy, cz + dz * (len / 2) + tz * (half + 1)), turn, depth + 1));
        }
    }
    pieces
}

/// An ocean monument: a prismarine temple on the sea floor, filled with
/// water, with wings, pillars, sea lanterns and a gold core in the middle.
pub fn ocean_monument() -> Arc<Template> {
    let (w, h) = (58, 23);
    let mut b = Builder::new([w, h, w]);
    let m = w / 2;
    // The base and the outer wall.
    b.fill([0, 0, 0], [w - 1, 0, w - 1], "prismarine_bricks");
    b.walls([0, 1, 0], [w - 1, 8, w - 1], "prismarine");
    b.fill([1, 1, 1], [w - 2, 8, w - 2], "water");
    for (x, z) in [(6, 6), (w - 7, 6), (6, w - 7), (w - 7, w - 7)] {
        b.fill([x - 2, 1, z - 2], [x + 2, 12, z + 2], "prismarine_bricks");
        b.fill([x - 1, 13, z - 1], [x + 1, 13, z + 1], "dark_prismarine");
        b.set(x, 14, z, "sea_lantern");
    }
    // The roof of the lower floor, and windows.
    b.fill([1, 9, 1], [w - 2, 9, w - 2], "prismarine_bricks");
    for i in (4..w - 4).step_by(6) {
        b.fill([i, 3, 0], [i + 1, 5, 0], "water");
        b.fill([i, 3, w - 1], [i + 1, 5, w - 1], "water");
        b.fill([0, 3, i], [0, 5, i + 1], "water");
        b.fill([w - 1, 3, i], [w - 1, 5, i + 1], "water");
        b.set(i, 9, m, "sea_lantern");
        b.set(m, 9, i, "sea_lantern");
    }
    // The entrance, front middle.
    b.fill([m - 3, 1, 0], [m + 3, 6, 0], "water");
    // The central tower, stepping in.
    for (k, y) in (10..h).enumerate() {
        let r = 16 - k as i32 * 1;
        if r < 3 {
            break;
        }
        b.walls([m - r, y, m - r], [m + r, y, m + r], if k % 3 == 2 { "dark_prismarine" } else { "prismarine_bricks" });
        b.fill([m - r + 1, y, m - r + 1], [m + r - 1, y, m + r - 1], "water");
    }
    // The treasure: eight gold blocks wrapped in dark prismarine.
    b.fill([m - 3, 10, m - 3], [m + 2, 15, m + 2], "dark_prismarine");
    b.fill([m - 2, 11, m - 2], [m + 1, 14, m + 1], "water");
    b.fill([m - 1, 12, m - 1], [m, 13, m], "gold_block");
    // Sponges in a side room.
    b.fill([8, 1, m - 3], [12, 4, m + 3], "prismarine");
    b.fill([9, 1, m - 2], [11, 3, m + 2], "wet_sponge");
    b.fill([12, 1, m - 1], [12, 3, m + 1], "water");
    b.done()
}

/// A woodland mansion: two dark oak storeys on a cobblestone base, with
/// rooms off a central hall, glass windows and a stepped roof; chests in
/// the corner rooms.
pub fn woodland_mansion(r: &mut Xoroshiro) -> Arc<Template> {
    let (w, d) = (31, 25);
    let mut b = Builder::new([w, 20, d]);
    b.fill([0, 0, 0], [w - 1, 1, d - 1], "cobblestone");
    for floor in 0..2 {
        let y0 = 2 + floor * 6;
        b.walls([0, y0, 0], [w - 1, y0 + 5, d - 1], "dark_oak_planks");
        b.fill([1, y0, 1], [w - 2, y0 + 4, d - 2], "air");
        b.fill([1, y0 + 5, 1], [w - 2, y0 + 5, d - 2], if floor == 0 { "birch_planks" } else { "dark_oak_planks" });
        // Logs at the corners and every few blocks.
        for x in (0..w).step_by(6) {
            b.fill([x, y0, 0], [x, y0 + 5, 0], "dark_oak_log[axis=y]");
            b.fill([x, y0, d - 1], [x, y0 + 5, d - 1], "dark_oak_log[axis=y]");
        }
        for z in (0..d).step_by(6) {
            b.fill([0, y0, z], [0, y0 + 5, z], "dark_oak_log[axis=y]");
            b.fill([w - 1, y0, z], [w - 1, y0 + 5, z], "dark_oak_log[axis=y]");
        }
        // Windows.
        for x in (3..w - 2).step_by(6) {
            b.fill([x, y0 + 1, 0], [x + 1, y0 + 3, 0], "glass_pane[east=true,west=true]");
            b.fill([x, y0 + 1, d - 1], [x + 1, y0 + 3, d - 1], "glass_pane[east=true,west=true]");
        }
        for z in (3..d - 2).step_by(6) {
            b.fill([0, y0 + 1, z], [0, y0 + 3, z + 1], "glass_pane[north=true,south=true]");
            b.fill([w - 1, y0 + 1, z], [w - 1, y0 + 3, z + 1], "glass_pane[north=true,south=true]");
        }
        // A hall down the middle, rooms either side.
        b.fill([1, y0, 9], [w - 2, y0 + 4, 9], "dark_oak_planks");
        b.fill([1, y0, 15], [w - 2, y0 + 4, 15], "dark_oak_planks");
        for x in (5..w - 2).step_by(8) {
            b.fill([x, y0, 1], [x, y0 + 4, 8], "dark_oak_planks");
            b.fill([x, y0, 16], [x, y0 + 4, d - 2], "dark_oak_planks");
            b.fill([x - 2, y0, 9], [x - 2, y0 + 1, 9], "air");
            b.fill([x - 2, y0, 15], [x - 2, y0 + 1, 15], "air");
        }
        // Carpet down the hall.
        let colour = if floor == 0 { "red_carpet" } else { "white_carpet" };
        b.fill([2, y0, 11], [w - 3, y0, 13], colour);
    }
    // The way in and stairs up.
    b.fill([m_door(w), 2, 0], [m_door(w) + 1, 4, 0], "air");
    for i in 0..6 {
        b.set(3 + i, 2 + i, 12, "dark_oak_stairs[facing=east]");
        b.fill([3 + i, 7, 11], [3 + i, 7, 13], "air");
    }
    // Chests in the corner rooms.
    for (x, z) in [(2, 2), (w - 3, 2), (2, d - 3), (w - 3, d - 3)] {
        if r.next_float() < 0.7 {
            b.chest(x, 8, z, "chest[facing=south]", "woodland_mansion");
        }
    }
    // The roof, stepping in.
    for k in 0..6 {
        let y = 14 + k;
        b.walls([k, y, k], [w - 1 - k, y, d - 1 - k], "dark_oak_planks");
        b.fill([k + 1, y, k + 1], [w - 2 - k, y, d - 2 - k], "air");
    }
    b.fill([6, 19, 6], [w - 7, 19, d - 7], "dark_oak_planks");
    b.done()
}

fn m_door(w: i32) -> i32 {
    w / 2 - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_structures_have_blocks() {
        let (p, floor) = desert_pyramid();
        assert!(p.blocks.len() > 500 && floor > 0);
        let mut r = Xoroshiro::from_seed(5);
        assert!(jungle_temple(&mut r).blocks.len() > 300);
        assert!(swamp_hut().0.blocks.len() > 50);
        assert!(buried_treasure().loot.len() == 1);
        let sh = stronghold(0, 20, 0, &mut r);
        assert!(sh.len() >= 3);
        assert!(ocean_monument().blocks.len() > 5000);
        assert!(woodland_mansion(&mut r).blocks.len() > 3000);
        let m = mineshaft(0, 20, 0, &mut r);
        assert!(m.len() >= 2);
        // No two corridors in the same place.
        for (i, a) in m.iter().enumerate() {
            for b in &m[i + 1..] {
                assert!(a.origin != b.origin || a.rot != b.rot);
            }
        }
    }
}
