//! Turns a 16×16×16 section into triangles: one quad for each block face
//! that can be seen, coloured per block and shaded per side.

use super::block::{block_index, colours, shape, Shape};
use super::chunk::{section_index, World};
use super::model::ModelSet;

/// One vertex: position inside the section (0..16), atlas texture
/// coordinates (0..65535 across the atlas), RGBA colour (multiplied with
/// the texture) and light levels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub uv: [u16; 2],
    pub color: [u8; 4],
    /// Sky light, block light (0..15), then two spare bytes.
    pub light: [u8; 4],
}

/// A point inside atlas slot 0, which is always plain white: flat colours.
const WHITE_UV: [u16; 2] = [1, 1];

/// The colour a block's tinted faces take (grass and leaves are grey in the
/// game's textures and coloured by biome; these are the plains colours).
pub fn tint_colour(state: u16) -> [u8; 3] {
    let name = super::blocks::BLOCKS[block_index(state as u32)].name;
    match name {
        "grass_block" | "short_grass" | "tall_grass" | "fern" | "large_fern" | "sugar_cane" | "potted_fern" | "bush" => [145, 189, 89],
        "spruce_leaves" => [97, 153, 97],
        "birch_leaves" => [128, 167, 85],
        "water" | "bubble_column" | "water_cauldron" => [63, 118, 228],
        "lily_pad" => [32, 128, 48],
        "redstone_wire" => [180, 20, 10],
        "attached_melon_stem" | "attached_pumpkin_stem" | "melon_stem" | "pumpkin_stem" => [160, 170, 40],
        n if n.ends_with("_leaves") && !n.starts_with("cherry") && !n.starts_with("azalea") && !n.starts_with("flowering") && !n.starts_with("pale") => [72, 181, 24],
        "vine" => [72, 181, 24],
        n if n.ends_with("_banner") => dye_colour(n.trim_end_matches("_banner").trim_end_matches("_wall")),
        _ => [255, 255, 255],
    }
}

/// The colours dyes give (banners).
pub fn dye_colour(dye: &str) -> [u8; 3] {
    let hex: u32 = match dye {
        "white" => 0xF9FFFE,
        "orange" => 0xF9801D,
        "magenta" => 0xC74EBD,
        "light_blue" => 0x3AB3DA,
        "yellow" => 0xFED83D,
        "lime" => 0x80C71F,
        "pink" => 0xF38BAA,
        "gray" => 0x474F52,
        "light_gray" => 0x9D9D97,
        "cyan" => 0x169C9C,
        "purple" => 0x8932B8,
        "blue" => 0x3C44AA,
        "brown" => 0x835432,
        "green" => 0x5E7C16,
        "red" => 0xB02E26,
        "black" => 0x1D1D21,
        _ => 0xFFFFFF,
    };
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

/// A banner's pattern layers, as tinted quads just off its flag.
fn banner_layers(mesh: &mut Vec<Vertex>, indices: &mut Vec<u32>, state: u16, layers: &[(String, [u8; 3])], at: [f32; 3], light: [u8; 4], models: &ModelSet) {
    let name = super::blocks::BLOCKS[block_index(state as u32)].name;
    let props = super::block::state_props(state as u32);
    let prop = |k: &str| props.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
    let k = 2.0 / 3.0;
    let (x1, x2) = (1.33, 14.67);
    let (y1, y2, back_z, turn) = if name.ends_with("_wall_banner") {
        (14.0 - 40.0 * k, 14.0, 1.33, (super::model::facing_turn(prop("facing")) + 180) % 360)
    } else if name.ends_with("_banner") {
        let top = 42.0 * k - 2.0 * k;
        (top - 40.0 * k, top, 8.67, super::model::rotation_turn(prop("rotation")))
    } else {
        return;
    };
    let front_z = back_z + k;
    for (i, (pattern, colour)) in layers.iter().take(16).enumerate() {
        let Some(&(front, back)) = models.banner_layers.get(pattern) else { continue };
        // Each layer a hair further out than the last.
        let lift = 0.02 * (i as f32 + 1.0);
        let color = [colour[0], colour[1], colour[2], 255];
        for (tex, corners) in [
            (front, [[x1, y2, front_z + lift], [x2, y2, front_z + lift], [x2, y1, front_z + lift], [x1, y1, front_z + lift]]),
            (back, [[x2, y2, back_z - lift], [x1, y2, back_z - lift], [x1, y1, back_z - lift], [x2, y1, back_z - lift]]),
        ] {
            let (slot, u, v) = tex;
            let uvs = [[0.0, 0.0], [u, 0.0], [u, v], [0.0, v]];
            let start = mesh.len() as u32;
            for c in 0..4 {
                let p = super::model::place(corners[c], 0, turn);
                mesh.push(Vertex {
                    pos: [at[0] + p[0] / 16.0, at[1] + p[1] / 16.0, at[2] + p[2] / 16.0],
                    uv: atlas_uv(models.atlas.uv(slot, uvs[c][0], uvs[c][1])),
                    color,
                    light,
                });
            }
            indices.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
        }
    }
}

/// The writing on a sign, as quads in front of its board.
fn sign_text(mesh: &mut Vec<Vertex>, indices: &mut Vec<u32>, state: u16, lines: &[String; 4], at: [f32; 3], light: [u8; 4], models: &ModelSet) {
    if models.glyphs.len() < 128 {
        return;
    }
    let name = super::blocks::BLOCKS[block_index(state as u32)].name;
    let props = super::block::state_props(state as u32);
    let Some((turn, front, middle)) = super::model::sign_frame(name, &props) else { return };
    // Font pixels to model pixels, as the game sizes sign writing.
    let k = 16.0 / 144.0;
    let z = front + 0.05;
    let color = [16, 16, 16, 255];
    for (row, line) in lines.iter().enumerate() {
        let glyph = |c: char| models.glyphs[if (c as u32) < 128 { c as usize } else { '?' as usize }];
        let width: f32 = line.chars().map(|c| glyph(c).1).sum::<f32>() - 1.0;
        let top = middle + 20.0 * k - row as f32 * 10.0 * k;
        let mut x = 8.0 - width.max(0.0) * k / 2.0;
        for c in line.chars().take(40) {
            let (slot, advance) = glyph(c);
            if c != ' ' {
                let (x1, x2, y1, y2) = (x, x + 8.0 * k, top - 8.0 * k, top);
                let corners = [[x1, y2, z], [x2, y2, z], [x2, y1, z], [x1, y1, z]];
                let uvs = [[0.0, 0.0], [16.0, 0.0], [16.0, 16.0], [0.0, 16.0]];
                let start = mesh.len() as u32;
                for i in 0..4 {
                    let p = super::model::place(corners[i], 0, turn);
                    mesh.push(Vertex {
                        pos: [at[0] + p[0] / 16.0, at[1] + p[1] / 16.0, at[2] + p[2] / 16.0],
                        uv: atlas_uv(models.atlas.uv(slot, uvs[i][0], uvs[i][1])),
                        color,
                        light,
                    });
                }
                indices.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
            }
            x += advance * k;
        }
    }
}

/// Light where a face looks out (the block in front of it).
fn light_at(world: &World, x: i32, y: i32, z: i32) -> [u8; 4] {
    let (sky, block) = world.light(x, y, z);
    [sky, block, 0, 0]
}

fn atlas_uv(uv: [f32; 2]) -> [u16; 2] {
    [(uv[0].clamp(0.0, 1.0) * 65535.0) as u16, (uv[1].clamp(0.0, 1.0) * 65535.0) as u16]
}

fn scale(c: [u8; 3], k: f32, alpha: u8) -> [u8; 4] {
    [
        (c[0] as f32 * k).min(255.0) as u8,
        (c[1] as f32 * k).min(255.0) as u8,
        (c[2] as f32 * k).min(255.0) as u8,
        alpha,
    ]
}

#[derive(Default, Debug)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    /// Opaque triangles first, then see-through ones (water, glass).
    pub indices: Vec<u32>,
    pub opaque_index_count: u32,
}

impl MeshData {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

#[derive(Clone, Copy)]
enum Face {
    Top,
    Bottom,
    South,
    North,
    East,
    West,
}

const FACES: [Face; 6] = [Face::Top, Face::Bottom, Face::South, Face::North, Face::East, Face::West];

impl Face {
    fn offset(self) -> (i32, i32, i32) {
        match self {
            Face::Top => (0, 1, 0),
            Face::Bottom => (0, -1, 0),
            Face::South => (0, 0, 1),
            Face::North => (0, 0, -1),
            Face::East => (1, 0, 0),
            Face::West => (-1, 0, 0),
        }
    }

    fn shade(self) -> f32 {
        match self {
            Face::Top => 1.0,
            Face::Bottom => 0.5,
            Face::South | Face::North => 0.8,
            Face::East | Face::West => 0.62,
        }
    }

    /// The four corners of the face of a box spanning y0..y1.
    fn corners(self, y0: f32, y1: f32) -> [[f32; 3]; 4] {
        match self {
            Face::Top => [[0.0, y1, 0.0], [0.0, y1, 1.0], [1.0, y1, 1.0], [1.0, y1, 0.0]],
            Face::Bottom => [[0.0, y0, 0.0], [1.0, y0, 0.0], [1.0, y0, 1.0], [0.0, y0, 1.0]],
            Face::South => [[0.0, y0, 1.0], [1.0, y0, 1.0], [1.0, y1, 1.0], [0.0, y1, 1.0]],
            Face::North => [[1.0, y0, 0.0], [0.0, y0, 0.0], [0.0, y1, 0.0], [1.0, y1, 0.0]],
            Face::East => [[1.0, y0, 1.0], [1.0, y0, 0.0], [1.0, y1, 0.0], [1.0, y1, 1.0]],
            Face::West => [[0.0, y0, 0.0], [0.0, y0, 1.0], [0.0, y1, 1.0], [0.0, y1, 0.0]],
        }
    }
}

/// A small, steady variation per block so flat colours read as texture.
fn noise(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ (z as u32).wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    0.93 + (h % 1000) as f32 / 1000.0 * 0.14
}

/// Whether the face of `me` toward a neighbour of shape `n` should be drawn.
/// `None` means the neighbour's chunk isn't loaded: hidden for now, and
/// redrawn when it loads.
fn face_visible(me: Shape, n: Option<Shape>, face: Face, top_open: bool, bottom_open: bool) -> bool {
    let Some(n) = n else { return false };
    // Faces inside a block's own space are always seen.
    if matches!(face, Face::Top) && top_open {
        return true;
    }
    if matches!(face, Face::Bottom) && bottom_open {
        return true;
    }
    if n.is_opaque_cube() {
        return false;
    }
    match me {
        Shape::Water => n != Shape::Water && n != Shape::Lava,
        Shape::Lava => n != Shape::Lava,
        Shape::Clear => n != Shape::Clear,
        _ => match (face, n) {
            (Face::Top, Shape::SlabBottom) => false,
            (Face::Bottom, Shape::SlabTop) => false,
            _ => true,
        },
    }
}

/// Builds the mesh for section `sy` of chunk (`cx`, `cz`): textured from
/// the game's models when `models` is given, else in flat colours.
pub fn build_section(world: &World, cx: i32, sy: usize, cz: i32, models: Option<&ModelSet>) -> MeshData {
    match models {
        Some(m) => build_textured(world, cx, sy, cz, m),
        None => build_flat(world, cx, sy, cz),
    }
}

fn build_textured(world: &World, cx: i32, sy: usize, cz: i32, models: &ModelSet) -> MeshData {
    let mut mesh = MeshData::default();
    let Some(chunk) = world.chunks.get(&(cx, cz)) else {
        return mesh;
    };
    let Some(section) = chunk.sections.get(sy).and_then(|s| s.as_ref()) else {
        return mesh;
    };
    let base_x = cx * 16;
    let base_z = cz * 16;
    let base_y = world.min_y + sy as i32 * 16;
    let state_at = |x: i32, y: i32, z: i32| -> Option<u16> {
        if (0..16).contains(&x) && (0..16).contains(&y) && (0..16).contains(&z) {
            Some(section[section_index(x as usize, y as usize, z as usize)])
        } else {
            world.block(base_x + x, base_y + y, base_z + z)
        }
    };
    let mut see_through: Vec<u32> = Vec::new();

    for y in 0..16i32 {
        for z in 0..16i32 {
            for x in 0..16i32 {
                let state = section[section_index(x as usize, y as usize, z as usize)];
                if state == 0 {
                    continue;
                }
                let me = shape(state);
                if me.is_liquid() {
                    // Fluids aren't block models: a box, lowered when nothing
                    // of the same fluid is above.
                    let above = state_at(x, y + 1, z).map(shape);
                    let y1 = if above == Some(me) { 1.0 } else { 0.875 };
                    let slot = if me == Shape::Water { models.water } else { models.lava };
                    let tint = if me == Shape::Water { tint_colour(state) } else { [255, 255, 255] };
                    let alpha = if me == Shape::Water { 190 } else { 255 };
                    for face in FACES {
                        let (dx, dy, dz) = face.offset();
                        let n = state_at(x + dx, y + dy, z + dz);
                        let ns = n.map(shape);
                        let hidden = match n {
                            None => true,
                            Some(ns_state) => models.is_full_opaque(ns_state) || ns == Some(me),
                        };
                        if hidden && !(matches!(face, Face::Top) && y1 < 1.0 && ns != Some(me)) {
                            continue;
                        }
                        let color = scale(tint, face.shade(), alpha);
                        let light = light_at(world, base_x + x + dx, base_y + y + dy, base_z + z + dz);
                        let start = mesh.vertices.len() as u32;
                        let corners = face.corners(0.0, y1);
                        let uvs = [[0.0, 0.0], [16.0, 0.0], [16.0, 16.0], [0.0, 16.0]];
                        for (i, c) in corners.iter().enumerate() {
                            mesh.vertices.push(Vertex {
                                pos: [x as f32 + c[0], y as f32 + c[1], z as f32 + c[2]],
                                uv: atlas_uv(models.atlas.uv(slot, uvs[i][0], uvs[i][1])),
                                color,
                                light,
                            });
                        }
                        let quad = [start, start + 1, start + 2, start, start + 2, start + 3];
                        if me == Shape::Water {
                            see_through.extend_from_slice(&quad);
                        } else {
                            mesh.indices.extend_from_slice(&quad);
                        }
                    }
                    continue;
                }
                let quads = models.quads(state);
                if quads.is_empty() {
                    continue;
                }
                let tint = tint_colour(state);
                let translucent = models.is_translucent(state);
                let my_block = block_index(state as u32);
                let own_light = light_at(world, base_x + x, base_y + y, base_z + z);
                for q in quads {
                    if let Some(d) = q.cull {
                        let (dx, dy, dz) = d.offset();
                        match state_at(x + dx, y + dy, z + dz) {
                            None => continue,
                            Some(n) => {
                                if models.is_full_opaque(n) {
                                    continue;
                                }
                                // Glass next to the same glass shows no seam.
                                if n != 0 && block_index(n as u32) == my_block && (translucent || me == Shape::Clear) {
                                    continue;
                                }
                            }
                        }
                    }
                    let base = if q.tint { tint } else { [255, 255, 255] };
                    let color = scale(base, q.shade, 255);
                    let light = match q.cull {
                        Some(d) => {
                            let (dx, dy, dz) = d.offset();
                            light_at(world, base_x + x + dx, base_y + y + dy, base_z + z + dz)
                        }
                        None => own_light,
                    };
                    let start = mesh.vertices.len() as u32;
                    for i in 0..4 {
                        let p = q.pos[i];
                        mesh.vertices.push(Vertex {
                            pos: [x as f32 + p[0], y as f32 + p[1], z as f32 + p[2]],
                            uv: atlas_uv(q.uv[i]),
                            color,
                            light,
                        });
                    }
                    let quad = [start, start + 1, start + 2, start, start + 2, start + 3];
                    if translucent {
                        see_through.extend_from_slice(&quad);
                    } else {
                        mesh.indices.extend_from_slice(&quad);
                    }
                }
                if let Some(layers) = world.banners.get(&(base_x + x, base_y + y, base_z + z)) {
                    let at = [x as f32, y as f32, z as f32];
                    banner_layers(&mut mesh.vertices, &mut mesh.indices, state, layers, at, own_light, models);
                }
                if let Some(lines) = world.texts.get(&(base_x + x, base_y + y, base_z + z)) {
                    let at = [x as f32, y as f32, z as f32];
                    sign_text(&mut mesh.vertices, &mut mesh.indices, state, lines, at, own_light, models);
                }
            }
        }
    }
    mesh.opaque_index_count = mesh.indices.len() as u32;
    mesh.indices.extend_from_slice(&see_through);
    mesh
}

fn build_flat(world: &World, cx: i32, sy: usize, cz: i32) -> MeshData {
    let mut mesh = MeshData::default();
    let Some(chunk) = world.chunks.get(&(cx, cz)) else {
        return mesh;
    };
    let Some(section) = chunk.sections.get(sy).and_then(|s| s.as_ref()) else {
        return mesh;
    };
    let base_x = cx * 16;
    let base_z = cz * 16;
    let base_y = world.min_y + sy as i32 * 16;

    let mut see_through: Vec<u32> = Vec::new();
    let lookup = |x: i32, y: i32, z: i32| -> Option<Shape> {
        if (0..16).contains(&x) && (0..16).contains(&y) && (0..16).contains(&z) {
            Some(shape(section[section_index(x as usize, y as usize, z as usize)]))
        } else {
            world.block(base_x + x, base_y + y, base_z + z).map(shape)
        }
    };

    for y in 0..16i32 {
        for z in 0..16i32 {
            for x in 0..16i32 {
                let state = section[section_index(x as usize, y as usize, z as usize)];
                let me = shape(state);
                let (y0, y1) = match me {
                    Shape::Air | Shape::Hidden | Shape::Barrier => continue,
                    Shape::SlabBottom => (0.0, 0.5),
                    Shape::SlabTop => (0.5, 1.0),
                    Shape::Water | Shape::Lava => {
                        let above = lookup(x, y + 1, z);
                        if above.map_or(false, |a| a == me) {
                            (0.0, 1.0)
                        } else {
                            (0.0, 0.875)
                        }
                    }
                    _ => (0.0, 1.0),
                };
                let (top_c, side_c) = colours(state);
                let n = noise(base_x + x, base_y + y, base_z + z);
                let alpha: u8 = match me {
                    Shape::Water => 170,
                    Shape::Clear => 110,
                    _ => 255,
                };
                let transparent = matches!(me, Shape::Water | Shape::Clear);
                for face in FACES {
                    let (dx, dy, dz) = face.offset();
                    let neighbour = lookup(x + dx, y + dy, z + dz);
                    if !face_visible(me, neighbour, face, y1 < 1.0, y0 > 0.0) {
                        continue;
                    }
                    let base = if matches!(face, Face::Top) { top_c } else { side_c };
                    let k = face.shade() * n;
                    let color = [
                        (base[0] as f32 * k).min(255.0) as u8,
                        (base[1] as f32 * k).min(255.0) as u8,
                        (base[2] as f32 * k).min(255.0) as u8,
                        alpha,
                    ];
                    let light = light_at(world, base_x + x + dx, base_y + y + dy, base_z + z + dz);
                    let start = mesh.vertices.len() as u32;
                    for c in face.corners(y0, y1) {
                        mesh.vertices.push(Vertex {
                            pos: [x as f32 + c[0], y as f32 + c[1], z as f32 + c[2]],
                            uv: WHITE_UV,
                            color,
                            light,
                        });
                    }
                    let quad = [start, start + 1, start + 2, start, start + 2, start + 3];
                    if transparent {
                        see_through.extend_from_slice(&quad);
                    } else {
                        mesh.indices.extend_from_slice(&quad);
                    }
                }
            }
        }
    }
    mesh.opaque_index_count = mesh.indices.len() as u32;
    mesh.indices.extend_from_slice(&see_through);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{Chunk, SECTION_VOLUME};

    fn world_with(blocks: &[(i32, i32, i32, u16)]) -> World {
        let mut w = World::new(0, 32);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.chunks.insert((cx, cz), Chunk { sections: vec![None, None], ..Default::default() });
            }
        }
        for &(x, y, z, s) in blocks {
            assert!(w.set_block(x, y, z, s));
        }
        w
    }

    #[test]
    fn lone_block_has_six_faces() {
        let w = world_with(&[(3, 3, 3, 1)]);
        let m = build_section(&w, 0, 0, 0, None);
        assert_eq!(m.vertices.len(), 24);
        assert_eq!(m.indices.len(), 36);
        assert_eq!(m.opaque_index_count, 36);
    }

    #[test]
    fn touching_blocks_hide_shared_faces() {
        let w = world_with(&[(3, 3, 3, 1), (4, 3, 3, 1)]);
        let m = build_section(&w, 0, 0, 0, None);
        assert_eq!(m.vertices.len(), 40); // 12 faces minus the 2 shared
    }

    #[test]
    fn faces_across_a_chunk_edge_are_hidden() {
        let w = world_with(&[(15, 3, 3, 1), (16, 3, 3, 1)]);
        let m = build_section(&w, 0, 0, 0, None);
        assert_eq!(m.vertices.len(), 20); // 5 faces
    }

    #[test]
    fn faces_toward_unloaded_chunks_are_hidden() {
        let mut w = World::new(0, 16);
        w.chunks.insert((0, 0), Chunk { sections: vec![Some(Box::new([0u16; SECTION_VOLUME]))], ..Default::default() });
        w.set_block(0, 5, 5, 1);
        let m = build_section(&w, 0, 0, 0, None);
        assert_eq!(m.vertices.len(), 20);
    }

    #[test]
    fn grass_is_not_drawn_and_water_is_see_through() {
        let water = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "water").unwrap().first as u16;
        let grass = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "short_grass").unwrap().first as u16;
        let w = world_with(&[(1, 1, 1, grass), (5, 5, 5, water)]);
        let m = build_section(&w, 0, 0, 0, None);
        assert_eq!(m.vertices.len(), 24);
        assert_eq!(m.opaque_index_count, 0);
        assert_eq!(m.indices.len(), 36);
        assert!(m.vertices.iter().all(|v| v.color[3] == 170));
        assert!(m.vertices.iter().any(|v| (v.pos[1] - 5.875).abs() < 1e-6));
    }

    #[test]
    fn vertex_is_24_bytes() {
        assert_eq!(std::mem::size_of::<Vertex>(), 24);
    }

    #[test]
    fn textured_cubes_use_models_and_cull() {
        use crate::world::blocks::STATE_COUNT;
        use crate::world::model::*;
        use std::sync::Arc;
        let atlas = AtlasLayout { columns: 4, width: 64, height: 64 };
        let mut faces: [Option<FaceDef>; 6] = Default::default();
        for d in Dir::ALL {
            faces[d as usize] = Some(FaceDef { uv: None, texture: 1, cull: Some(d), rotation: 0, tint: false });
        }
        let cube = Placed {
            elements: Arc::new(vec![Element { from: [0.0; 3], to: [16.0; 3], rotation: None, faces, shade: true }]),
            x: 0,
            y: 0,
        };
        let baked = Arc::new(bake(&[cube], &atlas));
        let empty = Arc::new(Vec::new());
        let n = STATE_COUNT as usize;
        let mut quads = vec![empty; n];
        let mut full = vec![false; n];
        quads[1] = baked;
        full[1] = true;
        let set = ModelSet { atlas, quads, full_opaque: full, translucent: vec![false; n], water: 2, lava: 3, mobs: Default::default(), glyphs: Vec::new(), skin_slots: (0, 0), banner_layers: Default::default() };
        let w = world_with(&[(3, 3, 3, 1), (4, 3, 3, 1)]);
        let m = build_section(&w, 0, 0, 0, Some(&set));
        assert_eq!(m.vertices.len(), 40);
        assert!(m.vertices.iter().all(|v| v.uv != WHITE_UV));
    }
}
