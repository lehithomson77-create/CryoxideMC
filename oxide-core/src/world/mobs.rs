//! Mob models: the game's boxy creatures, part by part, each box with its
//! place on the mob's texture. Coordinates are the game's model pixels
//! (y pointing down, 24 at the feet, the mob facing -z), as in its model
//! code; `mesh` turns them into the world.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use super::mesh::Vertex;
use super::model::AtlasLayout;

/// How a part moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Still,
    /// Turns with where the mob looks.
    Head,
    /// Swings while walking; the number is its phase (0 or π).
    Limb(f32),
    /// Held out in front (zombies), swinging a little.
    Reach(f32),
}

#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Where on the texture the box's unwrap starts.
    pub tex: (u32, u32),
    /// Box corner and size, relative to the pivot.
    pub origin: [f32; 3],
    pub size: [f32; 3],
    /// Makes the box this much bigger on every side (hat and wool layers).
    pub grow: f32,
    pub pivot: [f32; 3],
    /// Fixed turn (radians) about x, y, z.
    pub rot: [f32; 3],
    pub role: Role,
    /// Which of the model's textures (0: main, 1: second layer).
    pub layer: u8,
}

const fn p(tex: (u32, u32), origin: [f32; 3], size: [f32; 3], pivot: [f32; 3], role: Role) -> Part {
    Part { tex, origin, size, grow: 0.0, pivot, rot: [0.0; 3], role, layer: 0 }
}

/// A mob's model: textures to try (the first that exists wins; a second
/// list for a second layer) and its parts.
pub struct MobDef {
    pub textures: &'static [&'static str],
    pub layer2: &'static [&'static str],
    pub parts: Vec<Part>,
}

fn biped(textures: &'static [&'static str], thin: bool, reach: bool, tall_texture: bool) -> MobDef {
    let (aw, ao) = if thin { (2.0, -1.0) } else { (4.0, -2.0) };
    let arm = |phase: f32| if reach { Role::Reach(phase) } else { Role::Limb(phase) };
    // Skins 64×64 have their own left limbs; 64×32 ones reuse the right.
    let (left_arm, left_leg) = if tall_texture { ((32, 48), (16, 48)) } else { ((40, 16), (0, 16)) };
    let mut parts = vec![
        p((0, 0), [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, 0.0, 0.0], Role::Head),
        Part { grow: 0.5, ..p((32, 0), [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, 0.0, 0.0], Role::Head) },
        p((16, 16), [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0], [0.0, 0.0, 0.0], Role::Still),
        p((40, 16), [if thin { -1.0 } else { -3.0 }, -2.0, ao], [aw, 12.0, aw], [-5.0, 2.0, 0.0], arm(PI)),
        p(left_arm, [-1.0, -2.0, ao], [aw, 12.0, aw], [5.0, 2.0, 0.0], arm(0.0)),
        p((0, 16), [ao, 0.0, ao], [aw, 12.0, aw], [-1.9, 12.0, 0.0], Role::Limb(0.0)),
        p(left_leg, [ao, 0.0, ao], [aw, 12.0, aw], [1.9, 12.0, 0.0], Role::Limb(PI)),
    ];
    if thin {
        // Skeletons have no hat layer on their texture.
        parts.remove(1);
    }
    MobDef { textures, layer2: &[], parts }
}

/// The model for an entity type, if we have one.
pub fn def(name: &str) -> Option<MobDef> {
    let quad_legs = |tex: (u32, u32), size: [f32; 3], y: f32, front: f32, back: f32, x: f32| {
        let o = [-size[0] / 2.0, 0.0, -size[2] / 2.0];
        vec![
            p(tex, o, size, [-x, y, back], Role::Limb(0.0)),
            p(tex, o, size, [x, y, back], Role::Limb(PI)),
            p(tex, o, size, [-x, y, front], Role::Limb(PI)),
            p(tex, o, size, [x, y, front], Role::Limb(0.0)),
        ]
    };
    Some(match name {
        "player" => biped(&["entity/player/wide/steve"], false, false, true),
        "zombie" => biped(&["entity/zombie/zombie"], false, true, true),
        "husk" => biped(&["entity/zombie/husk"], false, true, true),
        "drowned" => biped(&["entity/zombie/drowned"], false, true, true),
        "zombified_piglin" | "piglin" | "piglin_brute" => return None,
        "skeleton" => biped(&["entity/skeleton/skeleton"], true, false, false),
        "stray" => biped(&["entity/skeleton/stray"], true, false, false),
        "wither_skeleton" => biped(&["entity/skeleton/wither_skeleton"], true, false, false),
        "creeper" => {
            let mut parts = vec![
                p((0, 0), [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, 6.0, 0.0], Role::Head),
                p((16, 16), [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0], [0.0, 6.0, 0.0], Role::Still),
            ];
            parts.extend(quad_legs((0, 16), [4.0, 6.0, 4.0], 18.0, -4.0, 4.0, 2.0));
            MobDef { textures: &["entity/creeper/creeper"], layer2: &[], parts }
        }
        "cow" | "mooshroom" => {
            let mut parts = vec![
                p((0, 0), [-4.0, -4.0, -6.0], [8.0, 8.0, 6.0], [0.0, 4.0, -8.0], Role::Head),
                p((22, 0), [-5.0, -5.0, -4.0], [1.0, 3.0, 1.0], [0.0, 4.0, -8.0], Role::Head),
                p((22, 0), [4.0, -5.0, -4.0], [1.0, 3.0, 1.0], [0.0, 4.0, -8.0], Role::Head),
                Part { rot: [FRAC_PI_2, 0.0, 0.0], ..p((18, 4), [-6.0, -10.0, -7.0], [12.0, 18.0, 10.0], [0.0, 5.0, 2.0], Role::Still) },
            ];
            parts.extend(quad_legs((0, 16), [4.0, 12.0, 4.0], 12.0, -6.0, 7.0, 4.0));
            let textures: &'static [&'static str] = if name == "cow" {
                &["entity/cow/temperate_cow", "entity/cow/cow"]
            } else {
                &["entity/cow/red_mooshroom", "entity/cow/mooshroom"]
            };
            MobDef { textures, layer2: &[], parts }
        }
        "pig" => {
            let mut parts = vec![
                p((0, 0), [-4.0, -4.0, -8.0], [8.0, 8.0, 8.0], [0.0, 12.0, -6.0], Role::Head),
                p((16, 16), [-2.0, 0.0, -9.0], [4.0, 3.0, 1.0], [0.0, 12.0, -6.0], Role::Head),
                Part { rot: [FRAC_PI_2, 0.0, 0.0], ..p((28, 8), [-5.0, -10.0, -7.0], [10.0, 16.0, 8.0], [0.0, 11.0, 2.0], Role::Still) },
            ];
            parts.extend(quad_legs((0, 16), [4.0, 6.0, 4.0], 18.0, -5.0, 7.0, 3.0));
            MobDef { textures: &["entity/pig/temperate_pig", "entity/pig/pig"], layer2: &[], parts }
        }
        "sheep" => {
            let mut parts = vec![
                p((0, 0), [-3.0, -4.0, -6.0], [6.0, 6.0, 8.0], [0.0, 6.0, -8.0], Role::Head),
                Part { rot: [FRAC_PI_2, 0.0, 0.0], ..p((28, 8), [-4.0, -10.0, -7.0], [8.0, 16.0, 6.0], [0.0, 5.0, 2.0], Role::Still) },
            ];
            parts.extend(quad_legs((0, 16), [4.0, 12.0, 4.0], 12.0, -5.0, 7.0, 3.0));
            // The wool: the same shapes, a little bigger, on the wool texture.
            let wool: Vec<Part> = parts
                .iter()
                .map(|q| Part { layer: 1, grow: if q.role == Role::Head { 0.6 } else if q.rot[0] != 0.0 { 1.75 } else { 0.5 }, ..*q })
                .collect();
            parts.extend(wool.into_iter().filter(|q| !matches!(q.role, Role::Limb(_)) || q.size[1] > 6.0));
            MobDef { textures: &["entity/sheep/sheep"], layer2: &["entity/sheep/sheep_wool", "entity/sheep/sheep_fur"], parts }
        }
        "chicken" => {
            let parts = vec![
                p((0, 0), [-2.0, -6.0, -2.0], [4.0, 6.0, 3.0], [0.0, 15.0, -4.0], Role::Head),
                p((14, 0), [-2.0, -4.0, -4.0], [4.0, 2.0, 2.0], [0.0, 15.0, -4.0], Role::Head),
                p((14, 4), [-1.0, -2.0, -3.0], [2.0, 2.0, 2.0], [0.0, 15.0, -4.0], Role::Head),
                Part { rot: [FRAC_PI_2, 0.0, 0.0], ..p((0, 9), [-3.0, -4.0, -3.0], [6.0, 8.0, 6.0], [0.0, 16.0, 0.0], Role::Still) },
                p((26, 0), [-1.0, 0.0, -3.0], [3.0, 5.0, 3.0], [-2.0, 19.0, 1.0], Role::Limb(0.0)),
                p((26, 0), [-1.0, 0.0, -3.0], [3.0, 5.0, 3.0], [1.0, 19.0, 1.0], Role::Limb(PI)),
                p((24, 13), [0.0, 0.0, -3.0], [1.0, 4.0, 6.0], [-4.0, 13.0, 0.0], Role::Still),
                p((24, 13), [-1.0, 0.0, -3.0], [1.0, 4.0, 6.0], [4.0, 13.0, 0.0], Role::Still),
            ];
            MobDef { textures: &["entity/chicken/temperate_chicken", "entity/chicken/chicken", "entity/chicken"], layer2: &[], parts }
        }
        "spider" | "cave_spider" => {
            let mut parts = vec![
                p((32, 4), [-4.0, -4.0, -8.0], [8.0, 8.0, 8.0], [0.0, 15.0, -3.0], Role::Head),
                p((0, 0), [-3.0, -3.0, -3.0], [6.0, 6.0, 6.0], [0.0, 15.0, 0.0], Role::Still),
                p((0, 12), [-5.0, -4.0, -6.0], [10.0, 8.0, 12.0], [0.0, 15.0, 9.0], Role::Still),
            ];
            let spread = [(2.0, FRAC_PI_4, FRAC_PI_4), (1.0, 0.3927, 0.58), (0.0, -0.3927, 0.58), (-1.0, -FRAC_PI_4, FRAC_PI_4)];
            for (i, (z, yr, zr)) in spread.iter().enumerate() {
                let phase = if i % 2 == 0 { 0.0 } else { PI };
                parts.push(Part { rot: [0.0, *yr, -*zr], ..p((18, 0), [-15.0, -1.0, -1.0], [16.0, 2.0, 2.0], [-4.0, 15.0, *z], Role::Limb(phase)) });
                parts.push(Part { rot: [0.0, -*yr, *zr], ..p((18, 0), [-1.0, -1.0, -1.0], [16.0, 2.0, 2.0], [4.0, 15.0, *z], Role::Limb(PI - phase)) });
            }
            let textures: &'static [&'static str] =
                if name == "spider" { &["entity/spider/spider"] } else { &["entity/spider/cave_spider"] };
            MobDef { textures, layer2: &[], parts }
        }
        "enderman" => {
            let parts = vec![
                p((0, 0), [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, -14.0, 0.0], Role::Head),
                p((32, 16), [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0], [0.0, -14.0, 0.0], Role::Still),
                p((56, 0), [-1.0, -2.0, -1.0], [2.0, 30.0, 2.0], [-5.0, -12.0, 0.0], Role::Limb(PI)),
                p((56, 0), [-1.0, -2.0, -1.0], [2.0, 30.0, 2.0], [5.0, -12.0, 0.0], Role::Limb(0.0)),
                p((56, 0), [-1.0, 0.0, -1.0], [2.0, 30.0, 2.0], [-2.0, -5.0, 0.0], Role::Limb(0.0)),
                p((56, 0), [-1.0, 0.0, -1.0], [2.0, 30.0, 2.0], [2.0, -5.0, 0.0], Role::Limb(PI)),
            ];
            MobDef { textures: &["entity/enderman/enderman"], layer2: &[], parts }
        }
        "villager" | "wandering_trader" => {
            let parts = vec![
                p((0, 0), [-4.0, -10.0, -4.0], [8.0, 10.0, 8.0], [0.0, 0.0, 0.0], Role::Head),
                p((24, 0), [-1.0, -1.0, -6.0], [2.0, 4.0, 2.0], [0.0, -2.0, 0.0], Role::Head),
                p((16, 20), [-4.0, 0.0, -3.0], [8.0, 12.0, 6.0], [0.0, 0.0, 0.0], Role::Still),
                Part { rot: [-0.75, 0.0, 0.0], ..p((44, 22), [-8.0, -2.0, -2.0], [4.0, 8.0, 4.0], [0.0, 3.0, -1.0], Role::Still) },
                Part { rot: [-0.75, 0.0, 0.0], ..p((44, 22), [4.0, -2.0, -2.0], [4.0, 8.0, 4.0], [0.0, 3.0, -1.0], Role::Still) },
                Part { rot: [-0.75, 0.0, 0.0], ..p((40, 38), [-4.0, 2.0, -2.0], [8.0, 4.0, 4.0], [0.0, 3.0, -1.0], Role::Still) },
                p((0, 22), [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], [-2.0, 12.0, 0.0], Role::Limb(0.0)),
                p((0, 22), [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], [2.0, 12.0, 0.0], Role::Limb(PI)),
            ];
            let textures: &'static [&'static str] =
                if name == "villager" { &["entity/villager/villager"] } else { &["entity/wandering_trader"] };
            MobDef { textures, layer2: &[], parts }
        }
        _ => return None,
    })
}

/// A face of a built part: atlas slot and how much of the slot it uses.
pub type FaceTex = Option<(u16, f32, f32)>;

/// A model ready to draw: each part with its six faces' textures, in the
/// game's face order (down, up, north, south, west, east).
pub struct MobModel {
    pub parts: Vec<(Part, [FaceTex; 6])>,
}

/// Where each face's picture sits in the unwrap of a box (x, y, w, h),
/// for down, up, north (front), south (back), west, east.
pub fn unwrap(part: &Part) -> [(u32, u32, u32, u32); 6] {
    let (u, v) = part.tex;
    let (w, h, d) = (part.size[0].round() as u32, part.size[1].round() as u32, part.size[2].round() as u32);
    [
        (u + d + w, v, w, d),
        (u + d, v, w, d),
        (u + d, v + d, w, h),
        (u + d + w + d, v + d, w, h),
        (u + d + w, v + d, d, h),
        (u, v + d, d, h),
    ]
}

/// Animation state for one mob.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    pub body_yaw: f32,
    pub head_yaw: f32,
    pub pitch: f32,
    /// How far it has walked (drives the swing) and how hard it's moving.
    pub swing: f32,
    pub amount: f32,
}

fn rotate(v: [f32; 3], r: [f32; 3]) -> [f32; 3] {
    // The game turns parts by z, then y, then x (applied x first).
    let (sx, cx) = r[0].sin_cos();
    let (sy, cy) = r[1].sin_cos();
    let (sz, cz) = r[2].sin_cos();
    let v = [v[0], v[1] * cx - v[2] * sx, v[1] * sx + v[2] * cx];
    let v = [v[0] * cy + v[2] * sy, v[1], -v[0] * sy + v[2] * cy];
    [v[0] * cz - v[1] * sz, v[0] * sz + v[1] * cz, v[2]]
}

/// Adds a mob's triangles: `base` is its feet relative to the camera.
#[allow(clippy::too_many_arguments)]
pub fn mesh(model: &MobModel, pose: &Pose, base: [f64; 3], scale: f32, light: [u8; 4], atlas: &AtlasLayout, out: &mut Vec<Vertex>) {
    let (sb, cb) = ((180.0 - pose.body_yaw).to_radians()).sin_cos();
    let head_turn = [pose.pitch.to_radians(), (pose.head_yaw - pose.body_yaw).to_radians(), 0.0];
    for (part, faces) in &model.parts {
        let swing = (pose.swing * 0.6662).cos() * pose.amount;
        let anim = match part.role {
            Role::Still => [0.0; 3],
            Role::Head => head_turn,
            Role::Limb(phase) => [((pose.swing * 0.6662 + phase).cos()) * 1.4 * pose.amount, 0.0, 0.0],
            Role::Reach(phase) => [-FRAC_PI_2 + swing * 0.2 * if phase == 0.0 { 1.0 } else { -1.0 }, 0.0, 0.0],
        };
        let g = part.grow;
        let lo = [part.origin[0] - g, part.origin[1] - g, part.origin[2] - g];
        let hi = [part.origin[0] + part.size[0] + g, part.origin[1] + part.size[1] + g, part.origin[2] + part.size[2] + g];
        // Each face's corners (top-left, top-right, bottom-right, bottom-
        // left as seen from outside) in the game's model space (y down).
        let (x1, y1, z1, x2, y2, z2) = (lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]);
        // In model space -y is up and the mob's own right is -x; the
        // picture on each face is drawn as seen from outside.
        let corners: [[[f32; 3]; 4]; 6] = [
            [[x1, y2, z1], [x2, y2, z1], [x2, y2, z2], [x1, y2, z2]],
            [[x1, y1, z2], [x2, y1, z2], [x2, y1, z1], [x1, y1, z1]],
            [[x1, y1, z1], [x2, y1, z1], [x2, y2, z1], [x1, y2, z1]],
            [[x2, y1, z2], [x1, y1, z2], [x1, y2, z2], [x2, y2, z2]],
            [[x2, y1, z1], [x2, y1, z2], [x2, y2, z2], [x2, y2, z1]],
            [[x1, y1, z2], [x1, y1, z1], [x1, y2, z1], [x1, y2, z2]],
        ];
        let shades = [0.5, 1.0, 0.8, 0.8, 0.6, 0.6];
        for f in 0..6 {
            let Some((slot, u, v)) = faces[f] else { continue };
            let pts = corners[f].map(|c| {
                // The part's own turn, then its animation, about the pivot.
                let c = rotate(rotate(c, part.rot), anim);
                let m = [c[0] + part.pivot[0], c[1] + part.pivot[1], c[2] + part.pivot[2]];
                // Model space to the world: flip x and y, feet at 0.
                let local = [-m[0] / 16.0 * scale, (24.0 - m[1]) / 16.0 * scale, m[2] / 16.0 * scale];
                let x = local[0] * cb + local[2] * sb;
                let z = -local[0] * sb + local[2] * cb;
                [(base[0] + x as f64) as f32, (base[1] + local[1] as f64) as f32, (base[2] + z as f64) as f32]
            });
            let uvs = [[0.0, 0.0], [u, 0.0], [u, v], [0.0, v]];
            let s = shades[f];
            let colour = [(255.0 * s) as u8, (255.0 * s) as u8, (255.0 * s) as u8, 255];
            let vs: Vec<Vertex> = (0..4)
                .map(|i| {
                    let uv = atlas.uv(slot, uvs[i][0], uvs[i][1]);
                    Vertex {
                        pos: pts[i],
                        uv: [(uv[0].clamp(0.0, 1.0) * 65535.0) as u16, (uv[1].clamp(0.0, 1.0) * 65535.0) as u16],
                        color: colour,
                        light,
                    }
                })
                .collect();
            for i in [0, 1, 2, 0, 2, 3] {
                out.push(vs[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwrap_of_a_head() {
        let head = p((0, 0), [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0; 3], Role::Head);
        let u = unwrap(&head);
        assert_eq!(u[1], (8, 0, 8, 8)); // top
        assert_eq!(u[2], (8, 8, 8, 8)); // face
        assert_eq!(u[5], (0, 8, 8, 8)); // the mob's right side
        assert_eq!(u[3], (24, 8, 8, 8)); // back
    }

    #[test]
    fn zombie_stands_on_the_ground_facing_its_yaw() {
        let d = def("zombie").unwrap();
        let faces = [Some((0u16, 16.0, 16.0)); 6];
        let model = MobModel { parts: d.parts.iter().map(|p| (*p, faces)).collect() };
        let atlas = AtlasLayout { columns: 4, width: 64, height: 64 };
        let mut out = Vec::new();
        mesh(&model, &Pose { body_yaw: 0.0, head_yaw: 0.0, ..Default::default() }, [0.0; 3], 1.0, [15, 0, 0, 0], &atlas, &mut out);
        let min_y = out.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min);
        let max_y = out.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
        assert!(min_y.abs() < 0.01, "feet at {min_y}");
        assert!((max_y - 2.0).abs() < 0.1, "head top at {max_y}");
        // Arms held forward: at yaw 0 the mob faces +z.
        let max_z = out.iter().map(|v| v.pos[2]).fold(f32::MIN, f32::max);
        assert!(max_z > 0.6, "arms reach to {max_z}");
        // Turned to yaw 90 (facing -x), the arms reach -x instead.
        out.clear();
        mesh(&model, &Pose { body_yaw: 90.0, head_yaw: 90.0, ..Default::default() }, [0.0; 3], 1.0, [15, 0, 0, 0], &atlas, &mut out);
        let min_x = out.iter().map(|v| v.pos[0]).fold(f32::MAX, f32::min);
        assert!(min_x < -0.6, "arms reach to x {min_x}");
    }

    #[test]
    fn cow_body_lies_flat() {
        let d = def("cow").unwrap();
        let body = d.parts.iter().find(|p| p.rot[0] != 0.0).unwrap();
        let faces = [Some((0u16, 16.0, 16.0)); 6];
        let model = MobModel { parts: vec![(*body, faces)] };
        let atlas = AtlasLayout { columns: 4, width: 64, height: 64 };
        let mut out = Vec::new();
        mesh(&model, &Pose::default(), [0.0; 3], 1.0, [15, 0, 0, 0], &atlas, &mut out);
        let span = |k: usize| {
            let lo = out.iter().map(|v| v.pos[k]).fold(f32::MAX, f32::min);
            let hi = out.iter().map(|v| v.pos[k]).fold(f32::MIN, f32::max);
            hi - lo
        };
        // 18 pixels long (z), 10 tall (y) once turned.
        assert!((span(2) - 18.0 / 16.0).abs() < 0.01 && (span(1) - 10.0 / 16.0).abs() < 0.01);
    }
}
