//! Block models, baked: the game's model elements (boxes with a texture per
//! face), turned and rotated as a blockstate says, into ready quads with
//! atlas texture coordinates. The JSON reading lives in `assets`; this part
//! is plain maths.

use std::sync::Arc;

/// A side of a block, numbered as the game numbers directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Dir {
    Down = 0,
    Up = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

impl Dir {
    pub const ALL: [Dir; 6] = [Dir::Down, Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East];

    pub fn from_name(s: &str) -> Option<Dir> {
        Some(match s {
            "down" | "bottom" => Dir::Down,
            "up" | "top" => Dir::Up,
            "north" => Dir::North,
            "south" => Dir::South,
            "west" => Dir::West,
            "east" => Dir::East,
            _ => return None,
        })
    }

    pub fn offset(self) -> (i32, i32, i32) {
        match self {
            Dir::Down => (0, -1, 0),
            Dir::Up => (0, 1, 0),
            Dir::North => (0, 0, -1),
            Dir::South => (0, 0, 1),
            Dir::West => (-1, 0, 0),
            Dir::East => (1, 0, 0),
        }
    }

    fn vector(self) -> [f32; 3] {
        let (x, y, z) = self.offset();
        [x as f32, y as f32, z as f32]
    }

    fn from_vector(v: [f32; 3]) -> Dir {
        let (ax, ay, az) = (v[0].abs(), v[1].abs(), v[2].abs());
        if ay >= ax && ay >= az {
            if v[1] > 0.0 { Dir::Up } else { Dir::Down }
        } else if ax >= az {
            if v[0] > 0.0 { Dir::East } else { Dir::West }
        } else if v[2] > 0.0 {
            Dir::South
        } else {
            Dir::North
        }
    }

    /// The game's face shading.
    pub fn shade(self) -> f32 {
        match self {
            Dir::Up => 1.0,
            Dir::Down => 0.5,
            Dir::North | Dir::South => 0.8,
            Dir::West | Dir::East => 0.6,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceDef {
    /// u1, v1, u2, v2 in 0..16; `None` takes them from the element's box.
    pub uv: Option<[f32; 4]>,
    /// Atlas slot of the texture.
    pub texture: u16,
    pub cull: Option<Dir>,
    /// 0, 90, 180 or 270: turns the texture clockwise.
    pub rotation: u16,
    pub tint: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElementRotation {
    pub origin: [f32; 3],
    /// 0 x, 1 y, 2 z.
    pub axis: u8,
    pub angle: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub rotation: Option<ElementRotation>,
    /// Indexed by `Dir as usize`.
    pub faces: [Option<FaceDef>; 6],
    pub shade: bool,
}

/// One model as a blockstate places it: its elements, turned by `x` then `y`
/// degrees (multiples of 90).
#[derive(Clone, Debug)]
pub struct Placed {
    pub elements: Arc<Vec<Element>>,
    pub x: u16,
    pub y: u16,
}

/// Where each atlas slot is: a grid of 16×16 tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasLayout {
    pub columns: u32,
    pub width: u32,
    pub height: u32,
}

impl AtlasLayout {
    /// The atlas u, v (0..1) of point (u, v) (0..16) in slot `slot`.
    pub fn uv(&self, slot: u16, u: f32, v: f32) -> [f32; 2] {
        let col = (slot as u32 % self.columns) as f32;
        let row = (slot as u32 / self.columns) as f32;
        // Pull in a hair so neighbouring tiles never bleed in.
        let inset = 0.02;
        let u = u.clamp(inset, 16.0 - inset);
        let v = v.clamp(inset, 16.0 - inset);
        [(col * 16.0 + u) / self.width as f32, (row * 16.0 + v) / self.height as f32]
    }
}

/// A ready quad: corners in block space (0..1), atlas uvs, the side whose
/// neighbour can hide it, whether it takes the block's tint, and its shade.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    pub pos: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub cull: Option<Dir>,
    pub tint: bool,
    pub shade: f32,
}

/// Corners (top-left, top-right, bottom-right, bottom-left as seen from
/// outside) of one face of a box, in 0..16, and the default uvs.
fn face_corners(dir: Dir, f: [f32; 3], t: [f32; 3]) -> ([[f32; 3]; 4], [f32; 4]) {
    let (x1, y1, z1) = (f[0], f[1], f[2]);
    let (x2, y2, z2) = (t[0], t[1], t[2]);
    match dir {
        Dir::North => ([[x2, y2, z1], [x1, y2, z1], [x1, y1, z1], [x2, y1, z1]], [16.0 - x2, 16.0 - y2, 16.0 - x1, 16.0 - y1]),
        Dir::South => ([[x1, y2, z2], [x2, y2, z2], [x2, y1, z2], [x1, y1, z2]], [x1, 16.0 - y2, x2, 16.0 - y1]),
        Dir::West => ([[x1, y2, z1], [x1, y2, z2], [x1, y1, z2], [x1, y1, z1]], [z1, 16.0 - y2, z2, 16.0 - y1]),
        Dir::East => ([[x2, y2, z2], [x2, y2, z1], [x2, y1, z1], [x2, y1, z2]], [16.0 - z2, 16.0 - y2, 16.0 - z1, 16.0 - y1]),
        Dir::Up => ([[x1, y2, z1], [x2, y2, z1], [x2, y2, z2], [x1, y2, z2]], [x1, z1, x2, z2]),
        Dir::Down => ([[x1, y1, z2], [x2, y1, z2], [x2, y1, z1], [x1, y1, z1]], [x1, 16.0 - z2, x2, 16.0 - z1]),
    }
}

fn rotate_about(p: [f32; 3], origin: [f32; 3], axis: u8, deg: f32) -> [f32; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    let v = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
    let r = match axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        1 => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
        _ => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
    };
    [r[0] + origin[0], r[1] + origin[1], r[2] + origin[2]]
}

/// A blockstate's `x` turn (90° steps): up becomes north.
fn turn_x(v: [f32; 3], steps: u16) -> [f32; 3] {
    let mut v = v;
    for _ in 0..steps % 4 {
        v = [v[0], v[2], -v[1]];
    }
    v
}

/// A blockstate's `y` turn (90° steps, clockwise from above): north becomes east.
fn turn_y(v: [f32; 3], steps: u16) -> [f32; 3] {
    let mut v = v;
    for _ in 0..steps % 4 {
        v = [-v[2], v[1], v[0]];
    }
    v
}

pub fn place(p: [f32; 3], x: u16, y: u16) -> [f32; 3] {
    let c = [p[0] - 8.0, p[1] - 8.0, p[2] - 8.0];
    let r = turn_y(turn_x(c, x / 90), y / 90);
    [r[0] + 8.0, r[1] + 8.0, r[2] + 8.0]
}

fn place_dir(d: Dir, x: u16, y: u16) -> Dir {
    Dir::from_vector(turn_y(turn_x(d.vector(), x / 90), y / 90))
}

/// A quad before atlas placement: corners in block space (0..1), texture
/// coordinates inside its own 16×16 texture, and the texture's slot.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalQuad {
    pub pos: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub slot: u16,
    pub cull: Option<Dir>,
    pub tint: bool,
    pub shade: f32,
}

/// Turns placed models into quads, each still on its own texture.
pub fn bake_local(models: &[Placed]) -> Vec<LocalQuad> {
    let mut out = Vec::new();
    for m in models {
        for e in m.elements.iter() {
            for dir in Dir::ALL {
                let Some(face) = &e.faces[dir as usize] else { continue };
                let (mut corners, default_uv) = face_corners(dir, e.from, e.to);
                if let Some(r) = &e.rotation {
                    for c in &mut corners {
                        *c = rotate_about(*c, r.origin, r.axis, r.angle);
                    }
                }
                for c in &mut corners {
                    *c = place(*c, m.x, m.y);
                }
                let [u1, v1, u2, v2] = face.uv.unwrap_or(default_uv);
                let uvs = [[u1, v1], [u2, v1], [u2, v2], [u1, v2]];
                let turns = (face.rotation / 90) as usize % 4;
                let mut uv = [[0.0f32; 2]; 4];
                for (i, out_uv) in uv.iter_mut().enumerate() {
                    *out_uv = uvs[(i + 4 - turns) % 4];
                }
                // The face's direction after every turn, for its shade.
                let n = cross(sub(corners[1], corners[0]), sub(corners[3], corners[0]));
                let facing = if n.iter().all(|v| v.abs() < 1e-6) { place_dir(dir, m.x, m.y) } else { Dir::from_vector(n) };
                out.push(LocalQuad {
                    pos: corners.map(|p| [p[0] / 16.0, p[1] / 16.0, p[2] / 16.0]),
                    uv,
                    slot: face.texture,
                    cull: face.cull.map(|d| place_dir(d, m.x, m.y)),
                    tint: face.tint,
                    shade: if e.shade { facing.shade() } else { 1.0 },
                });
            }
        }
    }
    out
}

/// Bakes placed models into quads with atlas texture coordinates.
pub fn bake(models: &[Placed], atlas: &AtlasLayout) -> Vec<Quad> {
    bake_local(models)
        .into_iter()
        .map(|q| Quad {
            pos: q.pos,
            uv: q.uv.map(|uv| atlas.uv(q.slot, uv[0], uv[1])),
            cull: q.cull,
            tint: q.tint,
            shade: q.shade,
        })
        .collect()
}

/// Side of an inventory icon, in pixels.
pub const ICON: usize = 32;

/// Draws a block model as an inventory icon (32×32 RGBA), seen from above
/// at the game's usual angle (30° down, turned 225°). `texel(slot, u, v)`
/// reads a texture pixel (u, v in 0..16).
pub fn render_icon(quads: &[LocalQuad], tint: [u8; 3], texel: impl Fn(u16, f32, f32) -> [u8; 4]) -> Vec<u8> {
    let mut rgba = vec![0u8; ICON * ICON * 4];
    let mut depth = vec![f32::NEG_INFINITY; ICON * ICON];
    let (sy, cy) = 225f32.to_radians().sin_cos();
    let (sx, cx) = 30f32.to_radians().sin_cos();
    let scale = ICON as f32 / 1.68;
    let project = |p: [f32; 3]| -> [f32; 3] {
        let (x, y, z) = (p[0] - 0.5, p[1] - 0.5, p[2] - 0.5);
        let (x1, z1) = (x * cy + z * sy, -x * sy + z * cy);
        let (y2, z2) = (y * cx - z1 * sx, y * sx + z1 * cx);
        [ICON as f32 / 2.0 + x1 * scale, ICON as f32 / 2.0 - y2 * scale, z2]
    };
    for q in quads {
        let p = q.pos.map(project);
        let shade = q.shade;
        let colour = if q.tint { tint } else { [255, 255, 255] };
        for tri in [[0usize, 1, 2], [0, 2, 3]] {
            let (a, b, c) = (p[tri[0]], p[tri[1]], p[tri[2]]);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-6 {
                continue;
            }
            let min_x = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
            let max_x = (a[0].max(b[0]).max(c[0]).ceil() as usize).min(ICON);
            let min_y = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
            let max_y = (a[1].max(b[1]).max(c[1]).ceil() as usize).min(ICON);
            for py in min_y..max_y {
                for px in min_x..max_x {
                    let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                    let w0 = ((b[0] - fx) * (c[1] - fy) - (b[1] - fy) * (c[0] - fx)) / area;
                    let w1 = ((c[0] - fx) * (a[1] - fy) - (c[1] - fy) * (a[0] - fx)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let z = w0 * a[2] + w1 * b[2] + w2 * c[2];
                    let i = py * ICON + px;
                    if z <= depth[i] {
                        continue;
                    }
                    let uv0 = q.uv[tri[0]];
                    let uv1 = q.uv[tri[1]];
                    let uv2 = q.uv[tri[2]];
                    let u = w0 * uv0[0] + w1 * uv1[0] + w2 * uv2[0];
                    let v = w0 * uv0[1] + w1 * uv1[1] + w2 * uv2[1];
                    let t = texel(q.slot, u, v);
                    if t[3] < 128 {
                        continue;
                    }
                    depth[i] = z;
                    for k in 0..3 {
                        rgba[i * 4 + k] = (t[k] as f32 * colour[k] as f32 / 255.0 * shade) as u8;
                    }
                    rgba[i * 4 + 3] = 255;
                }
            }
        }
    }
    rgba
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Points out of a face whose corners go top-left, top-right, ..., seen
/// from outside: (tr - tl) × (bl - tl) faces the viewer.
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    [-n[0], -n[1], -n[2]]
}

/// Every block state's baked model, and what the mesher needs to know about
/// it. Built by `assets` from the game's files.
pub struct ModelSet {
    pub atlas: AtlasLayout,
    pub quads: Vec<Arc<Vec<Quad>>>,
    /// Hides the faces of neighbours behind it.
    pub full_opaque: Vec<bool>,
    /// Drawn in the blended pass (water, stained glass, ice).
    pub translucent: Vec<bool>,
    pub water: u16,
    pub lava: u16,
    /// Mob models by entity type name.
    pub mobs: std::collections::HashMap<String, Arc<super::mobs::MobModel>>,
    /// Sign lettering: for each character code below 128, its atlas slot
    /// and how far the next letter starts (font pixels).
    pub glyphs: Vec<(u16, f32)>,
    /// Blank atlas slots kept for players' skins: the first, and how many.
    pub skin_slots: (u16, u16),
    /// Banner pattern pictures: the flag's front and back (slot, u, v).
    pub banner_layers: std::collections::HashMap<String, ((u16, f32, f32), (u16, f32, f32))>,
}

/// The quarter turn (0, 90, 180, 270) a model takes for a facing: models
/// face north before turning.
pub fn facing_turn(facing: Option<&str>) -> u16 {
    match facing {
        Some("east") => 90,
        Some("south") => 180,
        Some("west") => 270,
        _ => 0,
    }
}

/// A standing block's 16-step rotation, to the nearest quarter turn.
pub fn rotation_turn(rotation: Option<&str>) -> u16 {
    let r = rotation.and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    (((r + 2) / 4) % 4) * 90
}

/// Where a sign's writing goes: (turn, the front's z, the middle of the
/// lines' height), in model pixels before turning (writing faces south).
pub fn sign_frame(name: &str, props: &[(&str, &str)]) -> Option<(u16, f32, f32)> {
    let prop = |k: &str| props.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
    if name.ends_with("_wall_hanging_sign") {
        Some(((facing_turn(prop("facing")) + 180) % 360, 9.0, 5.0))
    } else if name.ends_with("_hanging_sign") {
        Some((rotation_turn(prop("rotation")), 9.0, 5.0))
    } else if name.ends_with("_wall_sign") {
        Some(((facing_turn(prop("facing")) + 180) % 360, 1.5, 8.5))
    } else if name.ends_with("_sign") {
        Some((rotation_turn(prop("rotation")), 8.75, 13.0))
    } else {
        None
    }
}

impl ModelSet {
    pub fn quads(&self, state: u16) -> &[Quad] {
        self.quads.get(state as usize).map(|q| q.as_slice()).unwrap_or(&[])
    }

    pub fn is_full_opaque(&self, state: u16) -> bool {
        self.full_opaque.get(state as usize).copied().unwrap_or(false)
    }

    pub fn is_translucent(&self, state: u16) -> bool {
        self.translucent.get(state as usize).copied().unwrap_or(false)
    }
}

/// Does this model fill its whole block with all six faces?
pub fn is_full_cube(models: &[Placed]) -> bool {
    if models.len() != 1 || models[0].elements.len() != 1 {
        return false;
    }
    let e = &models[0].elements[0];
    e.rotation.is_none() && e.from == [0.0, 0.0, 0.0] && e.to == [16.0, 16.0, 16.0] && e.faces.iter().all(|f| f.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATLAS: AtlasLayout = AtlasLayout { columns: 4, width: 64, height: 64 };

    fn face(tex: u16, cull: Option<Dir>) -> Option<FaceDef> {
        Some(FaceDef { uv: None, texture: tex, cull, rotation: 0, tint: false })
    }

    fn cube(tex_side: u16, tex_top: u16) -> Element {
        let mut faces: [Option<FaceDef>; 6] = Default::default();
        for d in Dir::ALL {
            let t = if matches!(d, Dir::Up | Dir::Down) { tex_top } else { tex_side };
            faces[d as usize] = face(t, Some(d));
        }
        Element { from: [0.0; 3], to: [16.0; 3], rotation: None, faces, shade: true }
    }

    fn placed(e: Element, x: u16, y: u16) -> Placed {
        Placed { elements: Arc::new(vec![e]), x, y }
    }

    #[test]
    fn cube_has_six_culled_faces() {
        let q = bake(&[placed(cube(1, 2), 0, 0)], &ATLAS);
        assert_eq!(q.len(), 6);
        let up = q.iter().find(|q| q.cull == Some(Dir::Up)).unwrap();
        assert!(up.pos.iter().all(|p| (p[1] - 1.0).abs() < 1e-6));
        assert_eq!(up.shade, 1.0);
        assert!(is_full_cube(&[placed(cube(1, 2), 0, 0)]));
    }

    #[test]
    fn south_face_texture_is_upright() {
        let q = bake(&[placed(cube(0, 0), 0, 0)], &ATLAS);
        let south = q.iter().find(|q| q.cull == Some(Dir::South)).unwrap();
        // Top-left corner (x 0, y 1) maps to the texture's top-left (u 0, v 0).
        assert_eq!(south.pos[0], [0.0, 1.0, 1.0]);
        assert!(south.uv[0][0] < 0.01 && south.uv[0][1] < 0.01);
        // Bottom-right maps to the tile's far corner.
        assert!((south.uv[2][0] - 16.0 / 64.0).abs() < 0.01);
    }

    #[test]
    fn y_turn_moves_a_north_face_to_the_east() {
        let mut faces: [Option<FaceDef>; 6] = Default::default();
        faces[Dir::North as usize] = face(3, Some(Dir::North));
        let e = Element { from: [0.0; 3], to: [16.0, 16.0, 2.0], rotation: None, faces, shade: true };
        let q = bake(&[placed(e, 0, 90)], &ATLAS);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].cull, Some(Dir::East));
        assert!(q[0].pos.iter().all(|p| (p[0] - 1.0).abs() < 1e-6));
        assert!((q[0].shade - 0.6).abs() < 1e-6);
    }

    #[test]
    fn x_turn_moves_up_to_north() {
        let mut faces: [Option<FaceDef>; 6] = Default::default();
        faces[Dir::Up as usize] = face(1, Some(Dir::Up));
        let e = Element { from: [0.0; 3], to: [16.0; 3], rotation: None, faces, shade: true };
        let q = bake(&[placed(e, 90, 0)], &ATLAS);
        assert_eq!(q[0].cull, Some(Dir::North));
        assert!(q[0].pos.iter().all(|p| p[2].abs() < 1e-6));
    }

    #[test]
    fn cross_plant_is_diagonal_and_unshaded_by_side() {
        // The game's cross: a thin plane turned 45° about y.
        let mut faces: [Option<FaceDef>; 6] = Default::default();
        faces[Dir::North as usize] = face(2, None);
        faces[Dir::South as usize] = face(2, None);
        let e = Element {
            from: [0.8, 0.0, 8.0],
            to: [15.2, 16.0, 8.0],
            rotation: Some(ElementRotation { origin: [8.0, 8.0, 8.0], axis: 1, angle: 45.0 }),
            faces,
            shade: false,
        };
        let q = bake(&[placed(e, 0, 0)], &ATLAS);
        assert_eq!(q.len(), 2);
        assert!(q.iter().all(|q| q.cull.is_none() && q.shade == 1.0));
        let p = q[0].pos;
        assert!((p[0][0] - p[1][0]).abs() > 0.5 && (p[0][2] - p[1][2]).abs() > 0.5);
    }

    #[test]
    fn icon_shows_top_and_two_sides() {
        let mut faces: [Option<FaceDef>; 6] = Default::default();
        for d in Dir::ALL {
            faces[d as usize] = Some(FaceDef { uv: None, texture: d as u16, cull: Some(d), rotation: 0, tint: false });
        }
        let e = Element { from: [0.0; 3], to: [16.0; 3], rotation: None, faces, shade: true };
        let q = bake_local(&[placed(e, 0, 0)]);
        // Each side its own colour, by slot.
        let icon = render_icon(&q, [255; 3], |slot, _, _| [slot as u8 * 40, 0, 0, 255]);
        let px = |x: usize, y: usize| icon[(y * ICON + x) * 4];
        let alpha = |x: usize, y: usize| icon[(y * ICON + x) * 4 + 3];
        // The top is up (slot 1), the corners are empty.
        assert_eq!(px(16, 6), 40);
        assert_eq!(alpha(0, 0), 0);
        // Left and right halves below the middle show two different sides.
        let (l, r) = (px(9, 22), px(23, 22));
        assert!(l != r && l != 40 && r != 40 && alpha(9, 22) == 255);
    }

    #[test]
    fn face_rotation_turns_uvs() {
        let mut faces: [Option<FaceDef>; 6] = Default::default();
        faces[Dir::Up as usize] = Some(FaceDef { uv: Some([0.0, 0.0, 16.0, 16.0]), texture: 0, cull: None, rotation: 90, tint: true });
        let e = Element { from: [0.0; 3], to: [16.0; 3], rotation: None, faces, shade: true };
        let q = bake(&[placed(e, 0, 0)], &ATLAS);
        // Turned clockwise: the top-right corner now shows the texture's top-left.
        assert!(q[0].uv[1][0] < 0.01 && q[0].uv[1][1] < 0.01);
        assert!(q[0].tint);
    }
}
