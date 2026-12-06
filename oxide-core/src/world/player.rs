//! The local player: movement with Minecraft's physics (20 ticks a second),
//! collisions with blocks, and the camera.

use super::block::shape;
use super::chunk::World;

pub const WIDTH: f64 = 0.6;
pub const HEIGHT: f64 = 1.8;
pub const SNEAK_HEIGHT: f64 = 1.5;
pub const EYE: f64 = 1.62;
pub const SNEAK_EYE: f64 = 1.27;
const GRAVITY: f64 = 0.08;
const DRAG: f64 = 0.98;
const JUMP: f64 = 0.42;
const STEP: f64 = 0.6;
const WALK_SPEED: f64 = 0.1;
const AIR_SPEED: f64 = 0.02;
const BLOCK_FRICTION: f64 = 0.6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    /// -1..1, forward positive.
    pub forward: f32,
    /// -1..1, right positive.
    pub strafe: f32,
    pub jump: bool,
    pub sneak: bool,
    pub sprint: bool,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    /// Degrees. 0 faces +Z (south), 90 faces -X (west).
    pub yaw: f32,
    /// Degrees. Positive looks down.
    pub pitch: f32,
    pub on_ground: bool,
    pub horizontal_collision: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    /// The previous tick's position, for smooth drawing between ticks.
    pub prev: (f64, f64, f64),
    /// Set once the server has placed us.
    pub placed: bool,
    /// Creative flight: allowed, and on now.
    pub may_fly: bool,
    pub flying: bool,
    /// The server's flying speed (0.05 normally).
    pub fly_speed: f32,
    /// Spectators fly through blocks.
    pub no_clip: bool,
    /// Feet or head in water / lava this tick.
    pub in_water: bool,
    pub in_lava: bool,
    /// Too hungry to sprint.
    pub tired: bool,
}

impl Default for Player {
    fn default() -> Self {
        Player {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
            horizontal_collision: false,
            sneaking: false,
            sprinting: false,
            prev: (0.0, 0.0, 0.0),
            placed: false,
            may_fly: false,
            flying: false,
            fly_speed: 0.05,
            no_clip: false,
            in_water: false,
            in_lava: false,
            tired: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Aabb {
    min: [f64; 3],
    max: [f64; 3],
}

impl Aabb {
    fn moved(self, d: [f64; 3]) -> Aabb {
        Aabb {
            min: [self.min[0] + d[0], self.min[1] + d[1], self.min[2] + d[2]],
            max: [self.max[0] + d[0], self.max[1] + d[1], self.max[2] + d[2]],
        }
    }

    fn expanded(self, d: [f64; 3]) -> Aabb {
        let mut b = self;
        for i in 0..3 {
            if d[i] < 0.0 {
                b.min[i] += d[i];
            } else {
                b.max[i] += d[i];
            }
        }
        b
    }

    /// How far this box can move along `axis` by `d` before hitting `other`.
    fn clip(&self, other: &Aabb, axis: usize, mut d: f64) -> f64 {
        let (a, b) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let eps = 1e-7;
        if other.max[a] <= self.min[a] + eps || other.min[a] >= self.max[a] - eps {
            return d;
        }
        if other.max[b] <= self.min[b] + eps || other.min[b] >= self.max[b] - eps {
            return d;
        }
        if d > 0.0 && other.min[axis] >= self.max[axis] - eps {
            d = d.min(other.min[axis] - self.max[axis]);
        } else if d < 0.0 && other.max[axis] <= self.min[axis] + eps {
            d = d.max(other.max[axis] - self.min[axis]);
        }
        d
    }
}

/// Block collision boxes touching `area`. Unloaded chunks count as solid,
/// so the player can't walk off into nothing.
fn colliders(world: &World, area: &Aabb) -> Vec<Aabb> {
    let mut out = Vec::new();
    let x0 = area.min[0].floor() as i32;
    let x1 = area.max[0].floor() as i32;
    let y0 = area.min[1].floor() as i32 - 1;
    let y1 = area.max[1].floor() as i32;
    let z0 = area.min[2].floor() as i32;
    let z1 = area.max[2].floor() as i32;
    for x in x0..=x1 {
        for z in z0..=z1 {
            for y in y0..=y1 {
                let (lo, hi) = match world.block(x, y, z) {
                    None => (0.0, 1.0),
                    Some(s) => match shape(s).collision() {
                        Some(c) => c,
                        None => continue,
                    },
                };
                out.push(Aabb {
                    min: [x as f64, y as f64 + lo, z as f64],
                    max: [x as f64 + 1.0, y as f64 + hi, z as f64 + 1.0],
                });
            }
        }
    }
    out
}

impl Player {
    pub fn height(&self) -> f64 {
        if self.sneaking {
            SNEAK_HEIGHT
        } else {
            HEIGHT
        }
    }

    pub fn eye(&self) -> f64 {
        if self.sneaking {
            SNEAK_EYE
        } else {
            EYE
        }
    }

    fn aabb(&self) -> Aabb {
        let h = WIDTH / 2.0;
        Aabb {
            min: [self.x - h, self.y, self.z - h],
            max: [self.x + h, self.y + self.height(), self.z + h],
        }
    }

    /// Moves by `d`, stopping at blocks. Returns the movement actually made.
    fn collide(&self, world: &World, d: [f64; 3]) -> [f64; 3] {
        let start = self.aabb();
        let blocks = colliders(world, &start.expanded(d));
        let mut b = start;
        let mut out = [0.0; 3];
        for axis in [1usize, 0, 2] {
            let mut m = d[axis];
            for c in &blocks {
                m = b.clip(c, axis, m);
            }
            let mut step = [0.0; 3];
            step[axis] = m;
            b = b.moved(step);
            out[axis] = m;
        }
        out
    }

    fn move_with_collisions(&mut self, world: &World, d: [f64; 3]) {
        if self.no_clip {
            self.x += d[0];
            self.y += d[1];
            self.z += d[2];
            self.on_ground = false;
            self.horizontal_collision = false;
            return;
        }
        let mut moved = self.collide(world, d);
        let blocked_x = (moved[0] - d[0]).abs() > 1e-7;
        let blocked_z = (moved[2] - d[2]).abs() > 1e-7;
        let falling_onto = d[1] < 0.0 && (moved[1] - d[1]).abs() > 1e-7;
        // Step up onto blocks up to 0.6 high, like stairs and slabs.
        if (self.on_ground || falling_onto) && (blocked_x || blocked_z) {
            let up = self.collide(world, [0.0, STEP, 0.0]);
            if up[1] > 0.0 {
                let saved = (self.x, self.y, self.z);
                self.y += up[1];
                let across = self.collide(world, [d[0], 0.0, d[2]]);
                self.x += across[0];
                self.z += across[2];
                let down = self.collide(world, [0.0, -up[1] - 1e-4 + d[1].min(0.0), 0.0]);
                self.y += down[1];
                let stepped = [self.x - saved.0, self.y - saved.1, self.z - saved.2];
                if stepped[0].hypot(stepped[2]) > moved[0].hypot(moved[2]) + 1e-7 {
                    moved = stepped;
                    self.x = saved.0;
                    self.y = saved.1;
                    self.z = saved.2;
                } else {
                    self.x = saved.0;
                    self.y = saved.1;
                    self.z = saved.2;
                }
            }
        }
        self.x += moved[0];
        self.y += moved[1];
        self.z += moved[2];
        self.horizontal_collision = (moved[0] - d[0]).abs() > 1e-7 || (moved[2] - d[2]).abs() > 1e-7;
        self.on_ground = d[1] < 0.0 && (moved[1] - d[1]).abs() > 1e-7;
        if (moved[0] - d[0]).abs() > 1e-7 {
            self.vx = 0.0;
        }
        if (moved[2] - d[2]).abs() > 1e-7 {
            self.vz = 0.0;
        }
        if (moved[1] - d[1]).abs() > 1e-7 {
            self.vy = 0.0;
        }
    }

    /// One game tick of movement.
    pub fn tick(&mut self, world: &World, input: Input) {
        self.prev = (self.x, self.y, self.z);
        if !self.placed {
            return;
        }
        // Don't fall through chunks that haven't arrived yet.
        if !world.is_loaded(self.x.floor() as i32, self.z.floor() as i32) {
            self.vx = 0.0;
            self.vy = 0.0;
            self.vz = 0.0;
            return;
        }
        self.sneaking = input.sneak && !self.flying;
        self.sprinting = input.sprint && input.forward > 0.5 && !self.sneaking && !self.tired;

        // What we're standing in.
        let fluid_at = |y: f64| world.block(self.x.floor() as i32, y.floor() as i32, self.z.floor() as i32).map(shape);
        let feet = fluid_at(self.y + 0.1);
        let head = fluid_at(self.y + self.eye());
        self.in_water = feet == Some(super::block::Shape::Water) || head == Some(super::block::Shape::Water);
        self.in_lava = feet == Some(super::block::Shape::Lava) || head == Some(super::block::Shape::Lava);

        let mut f = input.forward as f64;
        let mut s = input.strafe as f64;
        if self.sneaking {
            f *= 0.3;
            s *= 0.3;
        }

        if self.flying {
            // Creative flight: no gravity, jump to rise, sneak to sink.
            let fly = self.fly_speed as f64;
            let speed = if self.sprinting || input.sprint { fly * 2.0 } else { fly };
            self.accelerate(f, s, speed);
            if input.jump {
                self.vy += fly * 3.0;
            }
            if input.sneak {
                self.vy -= fly * 3.0;
            }
            let d = [self.vx, self.vy, self.vz];
            self.move_with_collisions(world, d);
            self.vy *= 0.6;
            self.vx *= 0.91;
            self.vz *= 0.91;
            // Landing ends flight (spectators keep flying).
            if self.on_ground && !self.no_clip {
                self.flying = false;
            }
            return;
        }

        if self.in_water || self.in_lava {
            // Swimming: slow, little gravity, jump to swim up.
            let lava = self.in_lava && !self.in_water;
            self.accelerate(f, s, 0.02);
            if input.jump {
                self.vy += 0.04;
            }
            let d = [self.vx, self.vy, self.vz];
            let start_y = self.y;
            self.move_with_collisions(world, d);
            let drag = if lava { 0.5 } else { 0.8 };
            self.vx *= drag;
            self.vz *= drag;
            self.vy = self.vy * drag - 0.02;
            // Climbing out onto a bank.
            if self.horizontal_collision && self.y - start_y < 0.6 {
                let probe = self.collide(world, [self.vx, self.vy + 0.6 - (self.y - start_y), self.vz]);
                if (probe[1] - (self.vy + 0.6 - (self.y - start_y))).abs() < 1e-7 {
                    self.vy = 0.3;
                }
            }
            return;
        }

        if input.jump && self.on_ground {
            self.vy = JUMP;
            if self.sprinting {
                let yaw = (self.yaw as f64).to_radians();
                self.vx -= yaw.sin() * 0.2;
                self.vz += yaw.cos() * 0.2;
            }
        }
        let mut speed = if self.on_ground {
            WALK_SPEED * (0.216_000_02 / (BLOCK_FRICTION * BLOCK_FRICTION * BLOCK_FRICTION))
        } else {
            AIR_SPEED
        };
        if self.sprinting {
            speed *= 1.3;
        }
        self.accelerate(f, s, speed);
        let d = [self.vx, self.vy, self.vz];
        self.move_with_collisions(world, d);
        let friction = if self.on_ground { BLOCK_FRICTION * 0.91 } else { 0.91 };
        self.vy = (self.vy - GRAVITY) * DRAG;
        self.vx *= friction;
        self.vz *= friction;
    }

    /// Pushes along the ground by the stick's direction.
    fn accelerate(&mut self, f: f64, s: f64, speed: f64) {
        let len = (f * f + s * s).sqrt();
        if len > 1e-4 {
            let scale = speed / len.max(1.0);
            let (fx, fz) = (f * scale, s * scale);
            let yaw = (self.yaw as f64).to_radians();
            let (sin, cos) = (yaw.sin(), yaw.cos());
            // Minecraft: forward is (-sin, cos); strafe right is (-cos, -sin).
            self.vx += -sin * fx - cos * fz;
            self.vz += cos * fx - sin * fz;
        }
    }

    /// The eye position, between the last tick and this one.
    pub fn eye_position(&self, partial: f64) -> [f64; 3] {
        let t = partial.clamp(0.0, 1.0);
        [
            self.prev.0 + (self.x - self.prev.0) * t,
            self.prev.1 + (self.y - self.prev.1) * t + self.eye(),
            self.prev.2 + (self.z - self.prev.2) * t,
        ]
    }

    pub fn look(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw = (self.yaw + dyaw).rem_euclid(360.0);
        self.pitch = (self.pitch + dpitch).clamp(-90.0, 90.0);
    }
}

/// Column-major 4×4 view-projection matrix for Metal (depth 0..1), with the
/// camera at the origin (geometry is drawn relative to the eye).
pub fn view_projection(yaw: f32, pitch: f32, fov_y_deg: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let phi = yaw.to_radians() + std::f32::consts::PI;
    let theta = pitch.to_radians();
    // Ry(phi): x' = x cos + z sin, z' = -x sin + z cos.
    let ry = [
        [phi.cos(), 0.0, -phi.sin(), 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [phi.sin(), 0.0, phi.cos(), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    // Rx(theta): y' = y cos - z sin, z' = y sin + z cos.
    let rx = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, theta.cos(), theta.sin(), 0.0],
        [0.0, -theta.sin(), theta.cos(), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let f = 1.0 / (fov_y_deg.to_radians() / 2.0).tan();
    let proj = [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ];
    let view = mul(&rx, &ry);
    let m = mul(&proj, &view);
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = m[c][r];
        }
    }
    out
}

/// Column-major multiply: a * b, where m[c][r] is column c, row r.
fn mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

#[cfg(test)]
mod swim_fly_tests {
    use super::*;
    use crate::world::chunk::{Chunk, World};

    fn flat(fill: u16) -> World {
        let mut w = World::new(0, 32);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.chunks.insert((cx, cz), Chunk { sections: vec![None, None], ..Default::default() });
            }
        }
        for x in -8..8 {
            for z in -8..8 {
                w.set_block(x, 3, z, 1);
                for y in 4..10 {
                    w.set_block(x, y, z, fill);
                }
            }
        }
        w
    }

    #[test]
    fn sinks_slowly_in_water_and_swims_up() {
        let water = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "water").unwrap().first as u16;
        let w = flat(water);
        let mut p = Player { x: 0.5, y: 8.0, z: 0.5, placed: true, ..Default::default() };
        for _ in 0..10 {
            p.tick(&w, Input::default());
        }
        assert!(p.in_water);
        assert!(p.y > 6.5, "sank too fast: {}", p.y);
        let y = p.y;
        for _ in 0..10 {
            p.tick(&w, Input { jump: true, ..Default::default() });
        }
        assert!(p.y > y);
    }

    #[test]
    fn flies_up_and_lands() {
        let w = flat(0);
        let mut p = Player { x: 0.5, y: 4.0, z: 0.5, placed: true, flying: true, may_fly: true, ..Default::default() };
        for _ in 0..10 {
            p.tick(&w, Input { jump: true, ..Default::default() });
        }
        assert!(p.y > 5.0 && p.flying);
        for _ in 0..40 {
            p.tick(&w, Input { sneak: true, ..Default::default() });
        }
        assert!(!p.flying && (p.y - 4.0).abs() < 1e-6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::Chunk;

    fn flat_world() -> World {
        let mut w = World::new(0, 32);
        for cx in -2..=2 {
            for cz in -2..=2 {
                w.chunks.insert((cx, cz), Chunk { sections: vec![None, None], ..Default::default() });
            }
        }
        for x in -32..32 {
            for z in -32..32 {
                w.set_block(x, 4, z, 1);
            }
        }
        w
    }

    fn placed(x: f64, y: f64, z: f64) -> Player {
        let mut p = Player::default();
        p.x = x;
        p.y = y;
        p.z = z;
        p.placed = true;
        p
    }

    #[test]
    fn falls_and_lands_on_the_ground() {
        let w = flat_world();
        let mut p = placed(0.5, 10.0, 0.5);
        for _ in 0..60 {
            p.tick(&w, Input::default());
        }
        assert!((p.y - 5.0).abs() < 1e-6, "y = {}", p.y);
        assert!(p.on_ground);
    }

    #[test]
    fn walks_forward_south_at_yaw_zero() {
        let w = flat_world();
        let mut p = placed(0.5, 5.0, 0.5);
        p.tick(&w, Input::default());
        let start_z = p.z;
        let input = Input { forward: 1.0, ..Default::default() };
        for _ in 0..20 {
            p.tick(&w, input);
        }
        assert!(p.z - start_z > 3.5, "moved {}", p.z - start_z);
        assert!(p.x.abs() - 0.5 < 1e-6);
        // Walking speed settles near 4.3 blocks a second.
        assert!(p.z - start_z < 4.6);
    }

    #[test]
    fn jumps_about_one_and_a_quarter_blocks() {
        let w = flat_world();
        let mut p = placed(0.5, 5.0, 0.5);
        p.tick(&w, Input::default());
        p.tick(&w, Input::default());
        assert!(p.on_ground);
        let mut top: f64 = 0.0;
        p.tick(&w, Input { jump: true, ..Default::default() });
        for _ in 0..20 {
            p.tick(&w, Input::default());
            top = top.max(p.y);
        }
        assert!(top - 5.0 > 1.15 && top - 5.0 < 1.3, "jumped {}", top - 5.0);
    }

    #[test]
    fn walls_stop_and_steps_climb() {
        let mut w = flat_world();
        for y in 5..8 {
            w.set_block(0, y, 3, 1);
        }
        w.set_block(3, 5, 3, 1); // a one-block step: too high to step onto
        let mut p = placed(0.5, 5.0, 0.5);
        p.tick(&w, Input::default());
        for _ in 0..40 {
            p.tick(&w, Input { forward: 1.0, ..Default::default() });
        }
        assert!(p.z < 3.0 - 0.3 + 1e-6 && p.z > 2.5, "z = {}", p.z);

        let slab = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "oak_slab").unwrap().first as u16 + 2;
        let mut w = flat_world();
        w.set_block(0, 5, 3, slab);
        let mut p = placed(0.5, 5.0, 0.5);
        p.tick(&w, Input::default());
        for _ in 0..40 {
            p.tick(&w, Input { forward: 1.0, ..Default::default() });
        }
        assert!(p.z > 4.0, "should step onto the slab, z = {}", p.z);
    }

    #[test]
    fn waits_for_its_chunk() {
        let w = World::new(0, 32);
        let mut p = placed(100.5, 10.0, 100.5);
        p.tick(&w, Input::default());
        assert_eq!(p.y, 10.0);
    }

    fn apply(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
        let v = [p[0], p[1], p[2], 1.0];
        let mut o = [0.0; 4];
        for r in 0..4 {
            o[r] = (0..4).map(|c| m[c * 4 + r] * v[c]).sum();
        }
        [o[0] / o[3], o[1] / o[3], o[2] / o[3]]
    }

    #[test]
    fn camera_looks_the_right_way() {
        // Yaw 0 looks south (+Z): a point ahead lands in the middle of the screen.
        let m = view_projection(0.0, 0.0, 70.0, 1.0, 0.05, 500.0);
        let c = apply(&m, [0.0, 0.0, 10.0]);
        assert!(c[0].abs() < 1e-4 && c[1].abs() < 1e-4 && c[2] > 0.0 && c[2] < 1.0);
        // East (+X) is on the left when facing south.
        assert!(apply(&m, [1.0, 0.0, 10.0])[0] < 0.0);
        // Up is up.
        assert!(apply(&m, [0.0, 1.0, 10.0])[1] > 0.0);
        // Yaw 90 looks west (-X).
        let m = view_projection(90.0, 0.0, 70.0, 1.0, 0.05, 500.0);
        let c = apply(&m, [-10.0, 0.0, 0.0]);
        assert!(c[0].abs() < 1e-4 && c[2] > 0.0 && c[2] < 1.0);
        // Pitch 90 looks straight down.
        let m = view_projection(0.0, 90.0, 70.0, 1.0, 0.05, 500.0);
        let c = apply(&m, [0.0, -10.0, 0.0]);
        assert!(c[0].abs() < 1e-3 && c[1].abs() < 1e-3);
        // Depth: near plane maps to 0, far plane to 1.
        let m = view_projection(0.0, 0.0, 70.0, 1.0, 0.05, 500.0);
        assert!(apply(&m, [0.0, 0.0, 0.05])[2].abs() < 1e-4);
        assert!((apply(&m, [0.0, 0.0, 500.0])[2] - 1.0).abs() < 1e-3);
    }
}
