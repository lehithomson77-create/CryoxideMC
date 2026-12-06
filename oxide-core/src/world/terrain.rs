//! A simple world generator for singleplayer: rolling hills of grass,
//! dirt and stone, sandy beaches and lakes at sea level, and oak trees.
//! Same seed, same world.

use super::block::state_of;
use super::chunk::{section_index, LightData, Section, SECTION_VOLUME};

pub const MIN_Y: i32 = -64;
pub const HEIGHT: i32 = 384;
pub const SEA: i32 = 62;

fn hash(seed: u64, x: i32, z: i32, salt: u64) -> u64 {
    let mut h = seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= (x as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h = h.rotate_left(31).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= (z as u32 as u64).wrapping_mul(0x27D4_EB2F_1656_67C5);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^ (h >> 32)
}

fn unit(seed: u64, x: i32, z: i32, salt: u64) -> f64 {
    (hash(seed, x, z, salt) >> 11) as f64 / (1u64 << 53) as f64
}

/// Smooth value noise in 0..1.
fn noise(seed: u64, x: f64, z: f64, salt: u64) -> f64 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (ix, iz) = (x0 as i32, z0 as i32);
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (sx, sz) = (s(fx), s(fz));
    let a = unit(seed, ix, iz, salt);
    let b = unit(seed, ix + 1, iz, salt);
    let c = unit(seed, ix, iz + 1, salt);
    let d = unit(seed, ix + 1, iz + 1, salt);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sz
}

fn fbm(seed: u64, x: f64, z: f64, salt: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    for o in 0..4 {
        sum += amp * noise(seed, x * freq, z * freq, salt + o);
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / 0.9375
}

/// The surface height at a column.
pub fn height_at(seed: u64, x: i32, z: i32) -> i32 {
    let (fx, fz) = (x as f64, z as f64);
    let hills = fbm(seed, fx / 160.0, fz / 160.0, 1);
    let detail = fbm(seed, fx / 40.0, fz / 40.0, 2);
    let mountains = (fbm(seed, fx / 400.0, fz / 400.0, 3) - 0.55).max(0.0) * 140.0;
    (SEA as f64 - 6.0 + hills * 28.0 + detail * 6.0 + mountains) as i32
}

fn has_tree(seed: u64, x: i32, z: i32) -> bool {
    let h = height_at(seed, x, z);
    h > SEA + 1 && h < 110 && unit(seed, x, z, 7) < 0.012 + fbm(seed, x as f64 / 60.0, z as f64 / 60.0, 8) * 0.02
}

struct Palette {
    stone: u16,
    dirt: u16,
    grass: u16,
    sand: u16,
    water: u16,
    bedrock: u16,
    log: u16,
    leaves: u16,
    gravel: u16,
    snow: u16,
}

fn palette() -> Palette {
    let s = |n: &str| state_of(n, &[]).unwrap_or(1);
    Palette {
        stone: s("stone"),
        dirt: s("dirt"),
        grass: s("grass_block"),
        sand: s("sand"),
        water: s("water"),
        bedrock: s("bedrock"),
        log: s("oak_log"),
        leaves: state_of("oak_leaves", &[("persistent", "true")]).unwrap_or(1),
        gravel: s("gravel"),
        snow: s("snow_block"),
    }
}

/// One chunk's blocks and sky light.
pub fn generate(seed: u64, cx: i32, cz: i32) -> (Vec<Option<Section>>, LightData) {
    let p = palette();
    let count = (HEIGHT / 16) as usize;
    let mut sections: Vec<Option<Section>> = (0..count).map(|_| None).collect();
    let set = |sections: &mut Vec<Option<Section>>, x: i32, y: i32, z: i32, state: u16| {
        let rel = y - MIN_Y;
        if !(0..HEIGHT).contains(&rel) || !(0..16).contains(&x) || !(0..16).contains(&z) {
            return;
        }
        let s = sections[(rel >> 4) as usize].get_or_insert_with(|| Box::new([0u16; SECTION_VOLUME]));
        s[section_index(x as usize, (rel & 15) as usize, z as usize)] = state;
    };
    let mut tops = [[MIN_Y; 16]; 16];
    for lz in 0..16 {
        for lx in 0..16 {
            let (wx, wz) = (cx * 16 + lx, cz * 16 + lz);
            let h = height_at(seed, wx, wz);
            let beach = h <= SEA + 1;
            for y in MIN_Y..=h.max(SEA) {
                let state = if y == MIN_Y || (y < MIN_Y + 4 && unit(seed, wx, wz, (y - MIN_Y) as u64 + 20) < 0.5) {
                    p.bedrock
                } else if y > h {
                    p.water
                } else if y == h {
                    if h > 120 {
                        p.snow
                    } else if beach {
                        if h < SEA - 4 { p.gravel } else { p.sand }
                    } else {
                        p.grass
                    }
                } else if y > h - 4 {
                    if beach { p.sand } else { p.dirt }
                } else {
                    p.stone
                };
                set(&mut sections, lx, y, lz, state);
            }
            tops[lz as usize][lx as usize] = h.max(SEA);
        }
    }
    // Trees, including the parts of neighbours' trees that reach in.
    for tz in -2..18 {
        for tx in -2..18 {
            let (wx, wz) = (cx * 16 + tx, cz * 16 + tz);
            if !has_tree(seed, wx, wz) {
                continue;
            }
            let base = height_at(seed, wx, wz) + 1;
            let trunk = 4 + (hash(seed, wx, wz, 9) % 3) as i32;
            for dy in -2..=1i32 {
                let r: i32 = if dy >= 0 { 1 } else { 2 };
                for dz in -r..=r {
                    for dx in -r..=r {
                        if r == 2 && dx.abs() == 2 && dz.abs() == 2 && unit(seed, wx + dx, wz + dz, (dy + 10) as u64) < 0.6 {
                            continue;
                        }
                        let (x, y, z) = (tx + dx, base + trunk + dy, tz + dz);
                        set(&mut sections, x, y, z, p.leaves);
                        if (0..16).contains(&x) && (0..16).contains(&z) {
                            let t = &mut tops[z as usize][x as usize];
                            *t = (*t).max(y);
                        }
                    }
                }
            }
            for dy in 0..trunk {
                set(&mut sections, tx, base + dy, tz, p.log);
            }
            if (0..16).contains(&tx) && (0..16).contains(&tz) {
                let t = &mut tops[tz as usize][tx as usize];
                *t = (*t).max(base + trunk - 1);
            }
        }
    }
    (sections, sky_light(&tops))
}

/// Sky light from column tops: full above, dark below (no spreading).
pub fn sky_light(tops: &[[i32; 16]; 16]) -> LightData {
    let n = (HEIGHT / 16) as usize + 2;
    let lowest = tops.iter().flatten().min().copied().unwrap_or(MIN_Y);
    let mut sky = Vec::with_capacity(n);
    for ls in 0..n {
        let y0 = MIN_Y + (ls as i32 - 1) * 16;
        if y0 > tops.iter().flatten().max().copied().unwrap_or(MIN_Y) {
            sky.push(None); // all open sky
            continue;
        }
        let mut a = vec![0u8; 2048];
        if y0 + 15 >= lowest {
            for y in 0..16 {
                for z in 0..16 {
                    for x in 0..16 {
                        if y0 + y > tops[z][x] {
                            let i = (y as usize) << 8 | z << 4 | x;
                            a[i >> 1] |= 15 << ((i & 1) * 4);
                        }
                    }
                }
            }
        }
        sky.push(Some(a.into_boxed_slice()));
    }
    LightData { sky, block: vec![None; n] }
}

/// Where a player starts: on dry land near the origin.
pub fn spawn(seed: u64) -> (f64, f64, f64) {
    for r in 0..64 {
        for (x, z) in [(r * 8, 0), (0, r * 8), (-r * 8, 0), (0, -r * 8)] {
            let h = height_at(seed, x, z);
            if h > SEA && !has_tree(seed, x, z) {
                return (x as f64 + 0.5, h as f64 + 1.0, z as f64 + 0.5);
            }
        }
    }
    (0.5, (height_at(seed, 0, 0).max(SEA) + 1) as f64, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{Chunk, World};

    #[test]
    fn same_seed_same_world_and_dry_spawn() {
        let (a, _) = generate(42, 3, -2);
        let (b, _) = generate(42, 3, -2);
        assert!(a.iter().zip(&b).all(|(x, y)| x.as_deref().map(|s| s.to_vec()) == y.as_deref().map(|s| s.to_vec())));
        let (sx, sy, sz) = spawn(42);
        let (cx, cz) = ((sx.floor() as i32) >> 4, (sz.floor() as i32) >> 4);
        let (sections, light) = generate(42, cx, cz);
        let mut w = World::new(MIN_Y, HEIGHT);
        w.chunks.insert((cx, cz), Chunk { sections, ..Default::default() });
        w.apply_light(cx, cz, light);
        let below = w.block(sx.floor() as i32, sy as i32 - 1, sz.floor() as i32).unwrap();
        assert_ne!(below, 0);
        assert_eq!(w.block(sx.floor() as i32, sy as i32, sz.floor() as i32), Some(0));
        assert_eq!(w.light(sx.floor() as i32, sy as i32 + 1, sz.floor() as i32).0, 15);
        assert_eq!(w.light(sx.floor() as i32, sy as i32 - 5, sz.floor() as i32).0, 0);
        assert_eq!(w.block(cx * 16, MIN_Y, cz * 16), Some(state_of("bedrock", &[]).unwrap()));
    }
}
