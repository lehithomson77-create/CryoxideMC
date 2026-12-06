//! Turns a 16×16×16 section into triangles: one quad for each block face
//! that can be seen, coloured per block and shaded per side.

use super::block::{colours, shape, Shape};
use super::chunk::{section_index, World};

/// One vertex: position inside the section (0..16) and RGBA colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub color: [u8; 4],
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

/// Builds the mesh for section `sy` of chunk (`cx`, `cz`).
pub fn build_section(world: &World, cx: i32, sy: usize, cz: i32) -> MeshData {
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
                    let start = mesh.vertices.len() as u32;
                    for c in face.corners(y0, y1) {
                        mesh.vertices.push(Vertex {
                            pos: [x as f32 + c[0], y as f32 + c[1], z as f32 + c[2]],
                            color,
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
                w.chunks.insert((cx, cz), Chunk { sections: vec![None, None] });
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
        let m = build_section(&w, 0, 0, 0);
        assert_eq!(m.vertices.len(), 24);
        assert_eq!(m.indices.len(), 36);
        assert_eq!(m.opaque_index_count, 36);
    }

    #[test]
    fn touching_blocks_hide_shared_faces() {
        let w = world_with(&[(3, 3, 3, 1), (4, 3, 3, 1)]);
        let m = build_section(&w, 0, 0, 0);
        assert_eq!(m.vertices.len(), 40); // 12 faces minus the 2 shared
    }

    #[test]
    fn faces_across_a_chunk_edge_are_hidden() {
        let w = world_with(&[(15, 3, 3, 1), (16, 3, 3, 1)]);
        let m = build_section(&w, 0, 0, 0);
        assert_eq!(m.vertices.len(), 20); // 5 faces
    }

    #[test]
    fn faces_toward_unloaded_chunks_are_hidden() {
        let mut w = World::new(0, 16);
        w.chunks.insert((0, 0), Chunk { sections: vec![Some(Box::new([0u16; SECTION_VOLUME]))] });
        w.set_block(0, 5, 5, 1);
        let m = build_section(&w, 0, 0, 0);
        assert_eq!(m.vertices.len(), 20);
    }

    #[test]
    fn grass_is_not_drawn_and_water_is_see_through() {
        let water = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "water").unwrap().first as u16;
        let grass = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "short_grass").unwrap().first as u16;
        let w = world_with(&[(1, 1, 1, grass), (5, 5, 5, water)]);
        let m = build_section(&w, 0, 0, 0);
        assert_eq!(m.vertices.len(), 24);
        assert_eq!(m.opaque_index_count, 0);
        assert_eq!(m.indices.len(), 36);
        assert!(m.vertices.iter().all(|v| v.color[3] == 170));
        assert!(m.vertices.iter().any(|v| (v.pos[1] - 5.875).abs() < 1e-6));
    }

    #[test]
    fn vertex_is_16_bytes() {
        assert_eq!(std::mem::size_of::<Vertex>(), 16);
    }
}
