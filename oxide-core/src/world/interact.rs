//! Aiming at blocks, and how long a block takes to break.

use super::block::{block_of, shape, Shape};
use super::chunk::World;
use super::model::Dir;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// The face that was hit (the block placed against it goes this way).
    pub face: Dir,
    pub point: [f64; 3],
}

/// The direction the player looks, from yaw and pitch in degrees.
pub fn look_vector(yaw: f32, pitch: f32) -> [f64; 3] {
    let (y, p) = ((yaw as f64).to_radians(), (pitch as f64).to_radians());
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}

/// The part of a block that can be aimed at, or `None` to look through it.
fn target_box(s: Shape) -> Option<(f64, f64)> {
    match s {
        Shape::Air | Shape::Water | Shape::Lava | Shape::Barrier => None,
        Shape::SlabBottom => Some((0.0, 0.5)),
        Shape::SlabTop => Some((0.5, 1.0)),
        _ => Some((0.0, 1.0)),
    }
}

/// Where a ray first enters a box: the distance and the face.
fn ray_box(o: [f64; 3], d: [f64; 3], min: [f64; 3], max: [f64; 3]) -> Option<(f64, Dir)> {
    let mut t_near = f64::NEG_INFINITY;
    let mut t_far = f64::INFINITY;
    let mut face = Dir::Up;
    for axis in 0..3 {
        if d[axis].abs() < 1e-12 {
            if o[axis] < min[axis] || o[axis] > max[axis] {
                return None;
            }
            continue;
        }
        let mut t1 = (min[axis] - o[axis]) / d[axis];
        let mut t2 = (max[axis] - o[axis]) / d[axis];
        let mut entry = match axis {
            0 => Dir::West,
            1 => Dir::Down,
            _ => Dir::North,
        };
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
            entry = match axis {
                0 => Dir::East,
                1 => Dir::Up,
                _ => Dir::South,
            };
        }
        if t1 > t_near {
            t_near = t1;
            face = entry;
        }
        t_far = t_far.min(t2);
        if t_near > t_far {
            return None;
        }
    }
    if t_far < 0.0 {
        return None;
    }
    Some((t_near.max(0.0), face))
}

/// The block under the crosshair within `reach` blocks, stepping voxel by
/// voxel along the ray. Stops at unloaded chunks.
pub fn raycast(world: &World, eye: [f64; 3], dir: [f64; 3], reach: f64) -> Option<Hit> {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len < 1e-9 {
        return None;
    }
    let d = [dir[0] / len, dir[1] / len, dir[2] / len];
    let mut cell = [eye[0].floor() as i32, eye[1].floor() as i32, eye[2].floor() as i32];
    let step = [d[0].signum() as i32, d[1].signum() as i32, d[2].signum() as i32];
    let mut t_max = [0.0f64; 3];
    let mut t_delta = [f64::INFINITY; 3];
    for a in 0..3 {
        if d[a].abs() > 1e-12 {
            let next = if d[a] > 0.0 { cell[a] as f64 + 1.0 } else { cell[a] as f64 };
            t_max[a] = (next - eye[a]) / d[a];
            t_delta[a] = 1.0 / d[a].abs();
        } else {
            t_max[a] = f64::INFINITY;
        }
    }
    let mut travelled = 0.0;
    while travelled <= reach {
        let state = world.block(cell[0], cell[1], cell[2])?;
        if let Some((lo, hi)) = target_box(shape(state)) {
            let min = [cell[0] as f64, cell[1] as f64 + lo, cell[2] as f64];
            let max = [cell[0] as f64 + 1.0, cell[1] as f64 + hi, cell[2] as f64 + 1.0];
            if let Some((t, face)) = ray_box(eye, d, min, max) {
                if t <= reach {
                    return Some(Hit {
                        x: cell[0],
                        y: cell[1],
                        z: cell[2],
                        face,
                        point: [eye[0] + d[0] * t, eye[1] + d[1] * t, eye[2] + d[2] * t],
                    });
                }
                return None;
            }
        }
        let a = if t_max[0] < t_max[1] {
            if t_max[0] < t_max[2] { 0 } else { 2 }
        } else if t_max[1] < t_max[2] {
            1
        } else {
            2
        };
        travelled = t_max[a];
        t_max[a] += t_delta[a];
        cell[a] += step[a];
    }
    None
}

/// Which tool a block wants: by the sound it makes (stone-like blocks
/// want a pickaxe, wooden ones an axe, earthy ones a shovel).
pub fn preferred_tool(state: u16) -> &'static str {
    let name = super::blocks::BLOCKS[super::block::block_index(state as u32)].name;
    let t = super::block_sounds::TYPES
        .get(super::block_sounds::BLOCK_TYPE.get(super::block::block_index(state as u32)).copied().unwrap_or(0) as usize)
        .map(|t| t.2)
        .unwrap_or("");
    if name.contains("leaves") || name.contains("hay") || name.contains("sculk") || name == "moss_block" || name.contains("wart_block") {
        return "hoe";
    }
    if name.contains("cobweb") || name.contains("wool") {
        return "sword";
    }
    match t {
        "block.wood.break" | "block.nether_wood.break" | "block.bamboo_wood.break" | "block.cherry_wood.break" | "block.stem.break"
        | "block.ladder.break" => "axe",
        "block.gravel.break" | "block.sand.break" | "block.snow.break" | "block.grass.break" | "block.rooted_dirt.break"
        | "block.mud.break" | "block.soul_sand.break" | "block.soul_soil.break" | "block.powder_snow.break" => {
            if name.contains("grass") && name != "grass_block" || name.contains("fern") || name.contains("flower") {
                ""
            } else {
                "shovel"
            }
        }
        _ if super::blocks::BLOCKS[super::block::block_index(state as u32)].needs_tool => "pickaxe",
        "block.stone.break" | "block.deepslate.break" | "block.metal.break" | "block.netherrack.break" | "block.basalt.break"
        | "block.tuff.break" | "block.calcite.break" | "block.copper.break" | "block.nether_bricks.break" | "block.polished_deepslate.break"
        | "block.deepslate_bricks.break" | "block.deepslate_tiles.break" | "block.amethyst_block.break" | "block.bone_block.break" => "pickaxe",
        _ => "",
    }
}

/// A tool's mining speed, and whether it can harvest blocks that need a
/// tool: (speed, harvests). Tier: wood 2, stone 4, copper 5, iron 6,
/// diamond 8, netherite 9, gold 12.
fn tool_speed(item: &str, wanted: &str) -> (f32, bool) {
    if wanted.is_empty() || !item.ends_with(&format!("_{wanted}")) {
        if wanted == "sword" && item.ends_with("_sword") {
            return (15.0, true);
        }
        if item == "shears" && wanted == "hoe" {
            return (15.0, true);
        }
        return (1.0, false);
    }
    let speed = match item.split('_').next().unwrap_or("") {
        "wooden" => 2.0,
        "stone" => 4.0,
        "copper" => 5.0,
        "iron" => 6.0,
        "diamond" => 8.0,
        "netherite" => 9.0,
        "golden" => 12.0,
        _ => 1.0,
    };
    (speed, true)
}

/// Ticks to break a block (`None`: can't be broken) with `tool` in hand
/// (an item name, or "" for the bare hand). The game's rule: progress per
/// tick is speed / hardness / 30, or / 100 when the block needs a tool the
/// player doesn't have, and 5× slower off the ground.
pub fn break_ticks_with(state: u16, on_ground: bool, tool: &str) -> Option<u32> {
    let b = block_of(state as u32);
    if b.hardness < 0.0 {
        return None;
    }
    if b.hardness == 0.0 {
        return Some(0);
    }
    let (speed, harvests) = tool_speed(tool, preferred_tool(state));
    let can_drop = !b.needs_tool || harvests;
    let mut per_tick = speed / b.hardness / if can_drop { 30.0 } else { 100.0 };
    if !on_ground {
        per_tick /= 5.0;
    }
    if per_tick >= 1.0 {
        return Some(0);
    }
    Some((1.0 / per_tick).ceil() as u32)
}

/// Ticks to break a block by hand.
pub fn break_ticks(state: u16, on_ground: bool) -> Option<u32> {
    break_ticks_with(state, on_ground, "")
}

/// Whether a block drops anything when broken with `tool`.
pub fn harvestable(state: u16, tool: &str) -> bool {
    let b = block_of(state as u32);
    !b.needs_tool || tool_speed(tool, preferred_tool(state)).1
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn hits_the_block_ahead() {
        let mut w = world();
        w.set_block(0, 5, 3, 1);
        let h = raycast(&w, [0.5, 5.5, 0.5], look_vector(0.0, 0.0), 5.0).unwrap();
        assert_eq!((h.x, h.y, h.z), (0, 5, 3));
        assert_eq!(h.face, Dir::North);
        assert!((h.point[2] - 3.0).abs() < 1e-9);
    }

    #[test]
    fn looks_down_onto_the_top_face() {
        let mut w = world();
        w.set_block(0, 3, 0, 1);
        let h = raycast(&w, [0.5, 5.6, 0.5], look_vector(0.0, 90.0), 5.0).unwrap();
        assert_eq!((h.x, h.y, h.z, h.face), (0, 3, 0, Dir::Up));
    }

    #[test]
    fn out_of_reach_and_through_air() {
        let mut w = world();
        w.set_block(0, 5, 9, 1);
        assert!(raycast(&w, [0.5, 5.5, 0.5], look_vector(0.0, 0.0), 5.0).is_none());
        // Looking west along negative x.
        w.set_block(-4, 5, 0, 1);
        let h = raycast(&w, [0.5, 5.5, 0.5], look_vector(90.0, 0.0), 5.0).unwrap();
        assert_eq!((h.x, h.face), (-4, Dir::East));
    }

    #[test]
    fn slabs_are_half_height_targets() {
        let slab = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "oak_slab").unwrap().first as u16 + 2;
        let mut w = world();
        w.set_block(0, 5, 3, slab);
        // Aim over the bottom slab: miss it.
        assert!(raycast(&w, [0.5, 5.75, 0.5], look_vector(0.0, 0.0), 5.0).is_none());
        assert!(raycast(&w, [0.5, 5.25, 0.5], look_vector(0.0, 0.0), 5.0).is_some());
    }

    #[test]
    fn break_times() {
        // Stone by hand: hardness 1.5, needs a pickaxe: 150 ticks.
        assert_eq!(break_ticks(1, true), Some(150));
        // Dirt: 0.5, no tool: 15 ticks.
        let dirt = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "dirt").unwrap().first as u16;
        assert_eq!(break_ticks(dirt, true), Some(15));
        assert_eq!(break_ticks(dirt, false), Some(75));
        assert_eq!(break_ticks(88, true), None); // bedrock
        // Stone with a wooden pickaxe: 1.5 / 2 → 23 ticks; and it drops.
        assert_eq!(break_ticks_with(1, true, "wooden_pickaxe"), Some(23));
        assert!(harvestable(1, "wooden_pickaxe") && !harvestable(1, ""));
        let log = crate::world::block::state_of("oak_log", &[]).unwrap();
        assert_eq!(preferred_tool(log), "axe");
        assert_eq!(preferred_tool(dirt), "shovel");
    }
}
