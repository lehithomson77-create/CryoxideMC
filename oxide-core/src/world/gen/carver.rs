//! Carvers: winding tunnels and ravines cut through the terrain after the
//! surface is laid (the game's configured carvers give how often, how high
//! and how wide). The carving here is OxideMC's own: a worm walks from a
//! start point, turning a little each step, and clears an ellipsoid round
//! itself that swells and narrows along the way.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::features::HeightP;
use super::rand::Xoroshiro;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CarverKind {
    Cave,
    Canyon,
}

/// A float that's either fixed or picked between two values.
#[derive(Clone, Copy, Debug)]
pub struct Range(pub f32, pub f32);

impl Range {
    pub fn sample(&self, r: &mut Xoroshiro) -> f32 {
        self.0 + r.next_float() * (self.1 - self.0)
    }
}

#[derive(Clone, Debug)]
pub struct Carver {
    pub kind: CarverKind,
    pub probability: f32,
    pub y: HeightP,
    pub y_scale: Range,
    /// Below this, carved space fills with lava.
    pub lava_level: i32,
    pub horizontal: Range,
    pub vertical: Range,
    /// How flat the floor is (-1: round, nearer 0: flatter).
    pub floor: Range,
}

/// One bite out of the terrain.
#[derive(Clone, Copy, Debug)]
pub struct Blob {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub rh: f64,
    pub rv: f64,
    pub floor: f64,
}

/// How far (in chunks) a tunnel can wander from where it starts.
pub const REACH: i32 = 8;

/// The blobs of tunnels starting in chunk (`cx`, `cz`) for one carver.
pub fn tunnels(c: &Carver, seed: u64, salt: u64, cx: i32, cz: i32, min_y: i32, height: i32) -> Vec<Blob> {
    let mut r = Xoroshiro::from_seed(seed ^ (cx as i64 as u64).wrapping_mul(0x5DEE_CE66_D1CE_4E5B) ^ (cz as i64 as u64).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ salt);
    let mut out = Vec::new();
    if r.next_float() >= c.probability {
        return out;
    }
    let count = match c.kind {
        CarverKind::Cave => {
            // Mostly one or two, now and then many.
            let a = r.next_int_bound(15) + 1;
            let b = r.next_int_bound(a) + 1;
            1 + r.next_int_bound(b)
        }
        CarverKind::Canyon => 1,
    };
    for _ in 0..count {
        let x = (cx * 16 + r.next_int_bound(16)) as f64;
        let Some(y) = c.y.sample(&mut r, min_y, height) else { continue };
        let z = (cz * 16 + r.next_int_bound(16)) as f64;
        let floor = c.floor.sample(&mut r) as f64;
        let (hm, vm) = (c.horizontal.sample(&mut r) as f64, c.vertical.sample(&mut r) as f64);
        match c.kind {
            CarverKind::Cave => {
                // Now and then a round room where tunnels meet.
                if r.next_int_bound(4) == 0 {
                    let size = 1.0 + r.next_float() as f64 * 6.0;
                    out.push(Blob { x, y: y as f64, z, rh: (1.5 + size) * hm, rv: (1.5 + size) * vm * c.y_scale.sample(&mut r) as f64 * 1.5, floor });
                }
                let branches = 1 + r.next_int_bound(4);
                for _ in 0..branches {
                    let yaw = r.next_float() as f64 * std::f64::consts::TAU;
                    let pitch = (r.next_float() as f64 - 0.5) / 4.0;
                    let mut thick = r.next_float() as f64 * 2.0 + r.next_float() as f64;
                    if r.next_int_bound(10) == 0 {
                        thick *= r.next_float() as f64 * r.next_float() as f64 * 3.0 + 1.0;
                    }
                    let steps = (REACH * 16 - 16) - r.next_int_bound(REACH * 4);
                    let ys = c.y_scale.sample(&mut r) as f64;
                    worm(&mut out, &mut r, (x, y as f64, z), yaw, pitch, thick, steps, hm, vm * ys, floor, false);
                }
            }
            CarverKind::Canyon => {
                let yaw = r.next_float() as f64 * std::f64::consts::TAU;
                let pitch = (r.next_float() as f64 - 0.5) / 4.0;
                let thick = (r.next_float() as f64 * 2.0 + r.next_float() as f64) * 2.0;
                let steps = (REACH * 16 - 16) - r.next_int_bound(REACH * 4);
                let ys = c.y_scale.sample(&mut r) as f64;
                worm(&mut out, &mut r, (x, y as f64, z), yaw, pitch, thick, steps, hm, vm * ys, floor, true);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn worm(
    out: &mut Vec<Blob>,
    r: &mut Xoroshiro,
    start: (f64, f64, f64),
    mut yaw: f64,
    mut pitch: f64,
    thick: f64,
    steps: i32,
    hm: f64,
    vm: f64,
    floor: f64,
    canyon: bool,
) {
    let (mut x, mut y, mut z) = start;
    let (mut dyaw, mut dpitch) = (0.0f64, 0.0f64);
    for i in 0..steps.max(1) {
        let along = i as f64 / steps.max(1) as f64;
        // Widest in the middle.
        let swell = 1.5 + (along * std::f64::consts::PI).sin() * thick;
        let rh = swell * hm;
        let rv = if canyon { swell * vm * 3.0 } else { swell * vm };
        x += yaw.cos() * pitch.cos();
        y += pitch.sin();
        z += yaw.sin() * pitch.cos();
        pitch *= if canyon { 0.7 } else { 0.92 };
        pitch += dpitch * 0.1;
        yaw += dyaw * 0.1;
        dpitch = dpitch * 0.9 + (r.next_float() as f64 - r.next_float() as f64) * r.next_float() as f64 * 2.0;
        dyaw = dyaw * 0.75 + (r.next_float() as f64 - r.next_float() as f64) * r.next_float() as f64 * 4.0;
        // Not every step bites, so tunnels look rough.
        if r.next_int_bound(4) != 0 || canyon {
            out.push(Blob { x, y, z, rh, rv, floor });
        }
    }
}

/// Remembers recent tunnels: each start is looked at by many chunks.
#[derive(Default)]
pub struct TunnelCache {
    map: Mutex<HashMap<(usize, i32, i32), Arc<Vec<Blob>>>>,
}

impl TunnelCache {
    pub fn get(&self, key: (usize, i32, i32), make: impl FnOnce() -> Vec<Blob>) -> Arc<Vec<Blob>> {
        if let Some(v) = self.map.lock().ok().and_then(|m| m.get(&key).cloned()) {
            return v;
        }
        let v = Arc::new(make());
        if let Ok(mut m) = self.map.lock() {
            if m.len() > 8192 {
                m.clear();
            }
            m.insert(key, v.clone());
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::surface::Anchor;

    #[test]
    fn caves_wander_and_repeat() {
        let c = Carver {
            kind: CarverKind::Cave,
            probability: 1.0,
            y: HeightP::Uniform(Anchor::Absolute(0), Anchor::Absolute(60)),
            y_scale: Range(0.5, 0.5),
            lava_level: -56,
            horizontal: Range(1.0, 1.0),
            vertical: Range(1.0, 1.0),
            floor: Range(-0.7, -0.7),
        };
        let a = tunnels(&c, 42, 1, 3, -2, -64, 384);
        let b = tunnels(&c, 42, 1, 3, -2, -64, 384);
        assert!(!a.is_empty());
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(&b).all(|(p, q)| p.x == q.x && p.y == q.y));
        // They go somewhere, but not too far.
        let far = a.iter().map(|p| (p.x - 56.0).abs().max((p.z + 24.0).abs())).fold(0.0, f64::max);
        assert!(far > 4.0 && far < (REACH * 16 + 16) as f64);
        let canyon = Carver { kind: CarverKind::Canyon, ..c };
        assert!(!tunnels(&canyon, 42, 2, 0, 0, -64, 384).is_empty());
    }
}
