//! Working out light, for worlds with no server to send it (singleplayer):
//! sky light falls straight down from the top of the world and spreads
//! sideways into caves and under overhangs; torches, glowstone, lava and
//! other bright blocks light their surroundings. Each step away loses one
//! level, as in the game.

use std::collections::VecDeque;
use std::sync::OnceLock;

use super::block::{block_index, shape, state_props, Shape};
use super::blocks::{BLOCKS, STATE_COUNT};
use super::chunk::{section_index, LightData, World};

/// How much light a block state gives off (0..15).
pub fn emission(state: u16) -> u8 {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    let table = TABLE.get_or_init(|| (0..STATE_COUNT as u32).map(emission_of).collect());
    table.get(state as usize).copied().unwrap_or(0)
}

fn emission_of(state: u32) -> u8 {
    let name = BLOCKS[block_index(state)].name;
    let props = state_props(state);
    let prop = |k: &str| props.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
    let lit = prop("lit") == Some("true");
    let count = |k: &str| prop(k).and_then(|v| v.parse::<u8>().ok()).unwrap_or(1);
    match name {
        "torch" | "wall_torch" | "end_rod" => 14,
        "cave_vines" | "cave_vines_plant" => {
            if prop("berries") == Some("true") {
                14
            } else {
                0
            }
        }
        "soul_torch" | "soul_wall_torch" | "soul_lantern" | "soul_fire" | "crying_obsidian" => 10,
        "lantern" | "glowstone" | "sea_lantern" | "jack_o_lantern" | "lava" | "fire" | "shroomlight" | "beacon"
        | "conduit" | "end_gateway" | "ochre_froglight" | "verdant_froglight" | "pearlescent_froglight" => 15,
        "nether_portal" => 11,
        "enchanting_table" | "ender_chest" | "glow_lichen" => 7,
        "sculk_catalyst" => 6,
        "amethyst_cluster" => 5,
        "large_amethyst_bud" => 4,
        "magma_block" => 3,
        "medium_amethyst_bud" => 2,
        "small_amethyst_bud" | "brewing_stand" | "brown_mushroom" | "dragon_egg" | "end_portal_frame" | "sculk_sensor"
        | "calibrated_sculk_sensor" => 1,
        "light" => prop("level").and_then(|v| v.parse().ok()).unwrap_or(15),
        "sea_pickle" if prop("waterlogged") == Some("true") => 3 + 3 * count("pickles"),
        "respawn_anchor" => match prop("charges").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0) {
            0 => 0,
            c => 3 + 4 * c.min(3),
        },
        "redstone_torch" | "redstone_wall_torch" if lit => 7,
        "redstone_lamp" | "campfire" if lit => 15,
        "soul_campfire" if lit => 10,
        "furnace" | "blast_furnace" | "smoker" if lit => 13,
        n if n.ends_with("copper_bulb") && lit => {
            if n.contains("oxidized") {
                4
            } else if n.contains("weathered") {
                8
            } else if n.contains("exposed") {
                12
            } else {
                15
            }
        }
        n if n.ends_with("candle") && lit => 3 * count("candles"),
        n if n.ends_with("candle_cake") && lit => 3,
        _ => 0,
    }
}

/// How much a block dims light passing through it: 15 stops it.
fn opacity(state: u16) -> u8 {
    match shape(state) {
        Shape::Air | Shape::Clear | Shape::Hidden | Shape::Barrier | Shape::SlabBottom | Shape::SlabTop => 0,
        Shape::Leaves | Shape::Water => 1,
        Shape::Lava => 15,
        Shape::Cube => 15,
    }
}

/// Works out sky and block light for chunk (`cx`, `cz`), taking the
/// neighbouring loaded chunks into account (light crosses edges).
pub fn compute(world: &World, cx: i32, cz: i32) -> LightData {
    const W: usize = 48;
    let h = world.height.max(16) as usize;
    let sections = h / 16;
    let idx = |x: usize, y: usize, z: usize| (y * W + z) * W + x;
    let mut op = vec![15u8; W * W * h];
    let mut sky = vec![0u8; W * W * h];
    let mut block = vec![0u8; W * W * h];
    let mut queue: VecDeque<u32> = VecDeque::new();

    // Blocks of the 3×3 chunks (unloaded ones stay solid: no light leaks).
    let mut loaded = [[false; 3]; 3];
    for (gz, row) in loaded.iter_mut().enumerate() {
        for (gx, slot) in row.iter_mut().enumerate() {
            let Some(chunk) = world.chunks.get(&(cx - 1 + gx as i32, cz - 1 + gz as i32)) else { continue };
            *slot = true;
            for sy in 0..sections {
                let sec = chunk.sections.get(sy).and_then(|s| s.as_deref());
                for y in 0..16 {
                    for z in 0..16 {
                        for x in 0..16 {
                            let i = idx(gx * 16 + x, sy * 16 + y, gz * 16 + z);
                            match sec {
                                Some(s) => {
                                    let st = s[section_index(x, y, z)];
                                    op[i] = opacity(st);
                                    let e = emission(st);
                                    if e > 0 {
                                        block[i] = e;
                                        queue.push_back(i as u32);
                                    }
                                }
                                None => op[i] = 0,
                            }
                        }
                    }
                }
            }
        }
    }

    let spread = |light: &mut Vec<u8>, queue: &mut VecDeque<u32>, op: &Vec<u8>| {
        while let Some(i) = queue.pop_front() {
            let i = i as usize;
            let level = light[i];
            if level <= 1 {
                continue;
            }
            let (x, rest) = (i % W, i / W);
            let (z, y) = (rest % W, rest / W);
            let mut visit = |j: usize| {
                let o = op[j];
                if o >= 15 {
                    return;
                }
                let next = level.saturating_sub(o.max(1));
                if next > light[j] {
                    light[j] = next;
                    queue.push_back(j as u32);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < W {
                visit(i + 1);
            }
            if z > 0 {
                visit(i - W);
            }
            if z + 1 < W {
                visit(i + W);
            }
            if y > 0 {
                visit(i - W * W);
            }
            if y + 1 < h {
                visit(i + W * W);
            }
        }
    };
    spread(&mut block, &mut queue, &op);

    // Sky: straight down through the open, then spread sideways.
    queue.clear();
    for z in 0..W {
        for x in 0..W {
            if !loaded[z / 16][x / 16] {
                continue;
            }
            let mut level = 15u8;
            for y in (0..h).rev() {
                let i = idx(x, y, z);
                let o = op[i];
                if o >= 15 {
                    break;
                }
                level = level.saturating_sub(o);
                if level == 0 {
                    break;
                }
                sky[i] = level;
            }
        }
    }
    // Only cells next to a darker neighbour need to spread.
    for y in 0..h {
        for z in 0..W {
            for x in 0..W {
                let i = idx(x, y, z);
                let l = sky[i];
                if l <= 1 {
                    continue;
                }
                let darker = (x > 0 && sky[i - 1] < l - 1 && op[i - 1] < 15)
                    || (x + 1 < W && sky[i + 1] < l - 1 && op[i + 1] < 15)
                    || (z > 0 && sky[i - W] < l - 1 && op[i - W] < 15)
                    || (z + 1 < W && sky[i + W] < l - 1 && op[i + W] < 15)
                    || (y > 0 && sky[i - W * W] < l - 1 && op[i - W * W] < 15);
                if darker {
                    queue.push_back(i as u32);
                }
            }
        }
    }
    spread(&mut sky, &mut queue, &op);

    // The middle chunk's arrays, one per light section.
    let n = sections + 2;
    let pack = |light: &Vec<u8>, sy: usize, full: u8| -> Option<Box<[u8]>> {
        let mut a = vec![0u8; 2048];
        let mut all = true;
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    let v = light[idx(16 + x, sy * 16 + y, 16 + z)];
                    all &= v == full;
                    let i = (y << 8) | (z << 4) | x;
                    a[i >> 1] |= (v & 15) << ((i & 1) * 4);
                }
            }
        }
        // A section of open sky needn't be stored (missing sky = 15).
        if full == 15 && all {
            None
        } else {
            Some(a.into_boxed_slice())
        }
    };
    let mut out_sky = vec![None; n];
    let mut out_block = vec![None; n];
    for sy in 0..sections {
        out_sky[sy + 1] = pack(&sky, sy, 15);
        out_block[sy + 1] = pack(&block, sy, 0);
    }
    out_sky[0] = Some(vec![0u8; 2048].into_boxed_slice());
    LightData { sky: out_sky, block: out_block }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::state_of;
    use crate::world::chunk::Chunk;

    fn world() -> World {
        let mut w = World::new(0, 32);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.chunks.insert((cx, cz), Chunk { sections: vec![None, None], ..Default::default() });
            }
        }
        w
    }

    #[test]
    fn torches_light_and_fade() {
        assert_eq!(emission(state_of("torch", &[]).unwrap()), 14);
        assert_eq!(emission(state_of("glowstone", &[]).unwrap()), 15);
        assert_eq!(emission(1), 0);
        let mut w = world();
        // A stone box from y 1 to 9 over the whole chunk (a cave), torch inside.
        for x in -16..32 {
            for z in -16..32 {
                w.set_block(x, 10, z, 1);
            }
        }
        w.set_block(5, 3, 5, state_of("torch", &[]).unwrap());
        let light = compute(&w, 0, 0);
        assert!(w.apply_light(0, 0, light));
        assert_eq!(w.light(5, 3, 5).1, 14);
        assert_eq!(w.light(8, 3, 5).1, 11);
        // Under the roof the sky can't reach.
        assert_eq!(w.light(5, 3, 5).0, 0);
        // Above it, full sky.
        assert_eq!(w.light(5, 12, 5).0, 15);
    }

    #[test]
    fn sky_spreads_under_an_overhang() {
        let mut w = world();
        for x in 0..8 {
            for z in 0..16 {
                w.set_block(x, 5, z, 1);
            }
        }
        let light = compute(&w, 0, 0);
        w.apply_light(0, 0, light);
        // Right under the roof's edge: one step from open sky.
        assert_eq!(w.light(7, 4, 8).0, 14);
        assert_eq!(w.light(4, 4, 8).0, 11);
        assert_eq!(w.light(10, 4, 8).0, 15);
    }
}

#[cfg(test)]
mod speed {
    #[test]
    fn real_terrain_chunk() {
        use crate::world::chunk::{Chunk, World};
        use crate::world::terrain;
        let mut w = World::new(terrain::MIN_Y, terrain::HEIGHT);
        for cx in -1..=1 {
            for cz in -1..=1 {
                let (sections, _) = terrain::generate(7, cx, cz);
                w.chunks.insert((cx, cz), Chunk { sections, ..Default::default() });
            }
        }
        let t = std::time::Instant::now();
        let light = super::compute(&w, 0, 0);
        eprintln!("light for one chunk: {:?}", t.elapsed());
        w.apply_light(0, 0, light);
        let top = terrain::height_at(7, 3, 3).max(terrain::SEA);
        assert_eq!(w.light(3, top + 2, 3).0, 15);
        assert_eq!(w.light(3, top - 8, 3).0, 0);
    }
}
