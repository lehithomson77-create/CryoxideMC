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
