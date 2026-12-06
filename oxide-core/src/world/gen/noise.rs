//! Noise: improved Perlin noise, octaves of it, the "normal" noise made of
//! two octave sets, and the blended noise the overworld's base shape uses.
//! Parameters (octaves, amplitudes, scales) come from the game's data files.

use super::rand::{Positional, Xoroshiro};

const GRADIENT: [[f64; 3]; 16] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [0.0, -1.0, -1.0],
];

fn smoothstep(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

fn lerp2(x: f64, y: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    lerp(y, lerp(x, a, b), lerp(x, c, d))
}

#[allow(clippy::too_many_arguments)]
fn lerp3(x: f64, y: f64, z: f64, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, h: f64) -> f64 {
    lerp(z, lerp2(x, y, a, b, c, d), lerp2(x, y, e, f, g, h))
}

/// Keeps coordinates in a range where doubles stay precise.
pub fn wrap(d: f64) -> f64 {
    d - (d / 3.355_443_2e7 + 0.5).floor() * 3.355_443_2e7
}

/// One octave of improved Perlin noise.
#[derive(Clone)]
pub struct ImprovedNoise {
    p: [u8; 256],
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
}

impl ImprovedNoise {
    pub fn new(r: &mut Xoroshiro) -> Self {
        let xo = r.next_double() * 256.0;
        let yo = r.next_double() * 256.0;
        let zo = r.next_double() * 256.0;
        let mut p = [0u8; 256];
        for (i, v) in p.iter_mut().enumerate() {
            *v = i as u8;
        }
        for i in 0..256 {
            let j = r.next_int_bound(256 - i as i32) as usize;
            p.swap(i, i + j);
        }
        ImprovedNoise { p, xo, yo, zo }
    }

    fn hash(&self, i: i32) -> i32 {
        self.p[(i & 255) as usize] as i32
    }

    fn grad(h: i32, x: f64, y: f64, z: f64) -> f64 {
        let g = GRADIENT[(h & 15) as usize];
        g[0] * x + g[1] * y + g[2] * z
    }

    pub fn noise(&self, x: f64, y: f64, z: f64) -> f64 {
        self.noise_scaled(x, y, z, 0.0, 0.0)
    }

    /// `y_scale`/`y_max` round the y fraction to steps (the blended noise's
    /// "smear").
    pub fn noise_scaled(&self, x: f64, y: f64, z: f64, y_scale: f64, y_max: f64) -> f64 {
        let (dx, dy, dz) = (x + self.xo, y + self.yo, z + self.zo);
        let (ix, iy, iz) = (dx.floor(), dy.floor(), dz.floor());
        let (fx, fy, fz) = (dx - ix, dy - iy, dz - iz);
        let fy_rounded = if y_scale != 0.0 {
            let t = if y_max >= 0.0 && y_max < fy { y_max } else { fy };
            (t / y_scale + 1.0e-7).floor() * y_scale
        } else {
            0.0
        };
        self.sample_and_lerp(ix as i32, iy as i32, iz as i32, fx, fy - fy_rounded, fz, fy)
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_and_lerp(&self, x: i32, y: i32, z: i32, fx: f64, fy: f64, fz: f64, fy_orig: f64) -> f64 {
        let i = self.hash(x);
        let j = self.hash(x + 1);
        let k = self.hash(i + y);
        let l = self.hash(i + y + 1);
        let m = self.hash(j + y);
        let n = self.hash(j + y + 1);
        let d = Self::grad(self.hash(k + z), fx, fy, fz);
        let e = Self::grad(self.hash(m + z), fx - 1.0, fy, fz);
        let f = Self::grad(self.hash(l + z), fx, fy - 1.0, fz);
        let g = Self::grad(self.hash(n + z), fx - 1.0, fy - 1.0, fz);
        let h = Self::grad(self.hash(k + z + 1), fx, fy, fz - 1.0);
        let o = Self::grad(self.hash(m + z + 1), fx - 1.0, fy, fz - 1.0);
        let p = Self::grad(self.hash(l + z + 1), fx, fy - 1.0, fz - 1.0);
        let q = Self::grad(self.hash(n + z + 1), fx - 1.0, fy - 1.0, fz - 1.0);
        lerp3(smoothstep(fx), smoothstep(fy_orig), smoothstep(fz), d, e, f, g, h, o, p, q)
    }
}

/// Octaves of Perlin noise, each twice the frequency and half the weight.
#[derive(Clone)]
pub struct PerlinNoise {
    /// Lowest frequency first.
    levels: Vec<Option<ImprovedNoise>>,
    amplitudes: Vec<f64>,
    lowest_input: f64,
    lowest_value: f64,
}

impl PerlinNoise {
    /// The modern way: each octave from its own name-derived generator.
    pub fn new(r: &mut Xoroshiro, first_octave: i32, amplitudes: &[f64]) -> Self {
        let factory = r.fork_positional();
        let levels = amplitudes
            .iter()
            .enumerate()
            .map(|(i, a)| if *a != 0.0 { Some(ImprovedNoise::new(&mut factory.from_hash_of(&format!("octave_{}", first_octave + i as i32)))) } else { None })
            .collect();
        Self::finish(levels, first_octave, amplitudes)
    }

    /// The old way (used by the blended noise): octaves drawn one after
    /// another from a single generator, highest frequency first.
    pub fn legacy(r: &mut Xoroshiro, first_octave: i32, amplitudes: &[f64]) -> Self {
        let n = amplitudes.len();
        let j = -first_octave;
        let mut levels: Vec<Option<ImprovedNoise>> = vec![None; n];
        let first = ImprovedNoise::new(r);
        if j >= 0 && (j as usize) < n && amplitudes[j as usize] != 0.0 {
            levels[j as usize] = Some(first);
        }
        for k in (0..j).rev() {
            if (k as usize) < n && amplitudes[k as usize] != 0.0 {
                levels[k as usize] = Some(ImprovedNoise::new(r));
            } else {
                r.consume(262);
            }
        }
        Self::finish(levels, first_octave, amplitudes)
    }

    fn finish(levels: Vec<Option<ImprovedNoise>>, first_octave: i32, amplitudes: &[f64]) -> Self {
        let n = amplitudes.len() as i32;
        PerlinNoise {
            levels,
            amplitudes: amplitudes.to_vec(),
            lowest_input: 2f64.powi(first_octave),
            lowest_value: 2f64.powi(n - 1) / (2f64.powi(n) - 1.0),
        }
    }

    pub fn value(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut sum = 0.0;
        let mut freq = self.lowest_input;
        let mut weight = self.lowest_value;
        for (level, amp) in self.levels.iter().zip(&self.amplitudes) {
            if let Some(n) = level {
                sum += amp * n.noise(wrap(x * freq), wrap(y * freq), wrap(z * freq)) * weight;
            }
            freq *= 2.0;
            weight /= 2.0;
        }
        sum
    }

    /// Octave `i` counting from the highest frequency.
    pub fn octave(&self, i: usize) -> Option<&ImprovedNoise> {
        let n = self.levels.len();
        if i < n {
            self.levels[n - 1 - i].as_ref()
        } else {
            None
        }
    }

    /// The largest value the noise can reach (for normalising).
    pub fn max_value(&self, factor: f64) -> f64 {
        let mut sum = 0.0;
        let mut weight = self.lowest_value;
        for (level, amp) in self.levels.iter().zip(&self.amplitudes) {
            if level.is_some() {
                sum += amp * factor * weight;
            }
            weight /= 2.0;
        }
        sum
    }
}

/// The game's "normal noise": two octave sets, one sampled slightly
/// stretched, scaled so most values fall in -1..1.
#[derive(Clone)]
pub struct NormalNoise {
    first: PerlinNoise,
    second: PerlinNoise,
    factor: f64,
}

const INPUT_FACTOR: f64 = 1.018_126_888_217_522_7;

impl NormalNoise {
    pub fn new(r: &mut Xoroshiro, first_octave: i32, amplitudes: &[f64]) -> Self {
        let first = PerlinNoise::new(r, first_octave, amplitudes);
        let second = PerlinNoise::new(r, first_octave, amplitudes);
        let lo = amplitudes.iter().position(|a| *a != 0.0).unwrap_or(0) as i32;
        let hi = amplitudes.iter().rposition(|a| *a != 0.0).unwrap_or(0) as i32;
        let expected = 0.1 * (1.0 + 1.0 / ((hi - lo) as f64 + 1.0));
        NormalNoise { first, second, factor: 1.0 / 6.0 / expected }
    }

    /// A named noise from the world's seed.
    pub fn named(world: &Positional, name: &str, first_octave: i32, amplitudes: &[f64]) -> Self {
        Self::new(&mut world.from_hash_of(name), first_octave, amplitudes)
    }

    pub fn value(&self, x: f64, y: f64, z: f64) -> f64 {
        let (a, b, c) = (x * INPUT_FACTOR, y * INPUT_FACTOR, z * INPUT_FACTOR);
        (self.first.value(x, y, z) + self.second.value(a, b, c)) * self.factor
    }
}

/// The overworld's old base shape: two big noises blended by a third.
#[derive(Clone)]
pub struct BlendedNoise {
    min_limit: PerlinNoise,
    max_limit: PerlinNoise,
    main: PerlinNoise,
    xz_multiplier: f64,
    y_multiplier: f64,
    xz_factor: f64,
    y_factor: f64,
    smear: f64,
}

impl BlendedNoise {
    pub fn new(world: &Positional, xz_scale: f64, y_scale: f64, xz_factor: f64, y_factor: f64, smear_scale_multiplier: f64) -> Self {
        let mut r = world.from_hash_of("minecraft:terrain");
        let min_limit = PerlinNoise::legacy(&mut r, -15, &[1.0; 16]);
        let max_limit = PerlinNoise::legacy(&mut r, -15, &[1.0; 16]);
        let main = PerlinNoise::legacy(&mut r, -7, &[1.0; 8]);
        let y_multiplier = 684.412 * y_scale;
        BlendedNoise {
            min_limit,
            max_limit,
            main,
            xz_multiplier: 684.412 * xz_scale,
            y_multiplier,
            xz_factor,
            y_factor,
            smear: y_multiplier * smear_scale_multiplier,
        }
    }

    pub fn value(&self, x: i32, y: i32, z: i32) -> f64 {
        let d = x as f64 * self.xz_multiplier;
        let e = y as f64 * self.y_multiplier;
        let f = z as f64 * self.xz_multiplier;
        let g = d / self.xz_factor;
        let h = e / self.y_factor;
        let l = f / self.xz_factor;
        let m = self.smear;
        let n = m / self.y_factor;
        let mut main = 0.0;
        let mut r = 1.0;
        for i in 0..8 {
            if let Some(noise) = self.main.octave(i) {
                main += noise.noise_scaled(wrap(g * r), wrap(h * r), wrap(l * r), n * r, h * r) / r;
            }
            r /= 2.0;
        }
        let t = (main / 10.0 + 1.0) / 2.0;
        let (only_max, only_min) = (t >= 1.0, t <= 0.0);
        let (mut lo, mut hi) = (0.0, 0.0);
        let mut r = 1.0;
        for i in 0..16 {
            let (v, w, xx, yy) = (wrap(d * r), wrap(e * r), wrap(f * r), m * r);
            if !only_max {
                if let Some(noise) = self.min_limit.octave(i) {
                    lo += noise.noise_scaled(v, w, xx, yy, e * r) / r;
                }
            }
            if !only_min {
                if let Some(noise) = self.max_limit.octave(i) {
                    hi += noise.noise_scaled(v, w, xx, yy, e * r) / r;
                }
            }
            r /= 2.0;
        }
        let t = t.clamp(0.0, 1.0);
        (lo / 512.0 + t * (hi / 512.0 - lo / 512.0)) / 128.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_smooth_bounded_and_seeded() {
        let world = Xoroshiro::from_seed(42).fork_positional();
        let n = NormalNoise::named(&world, "minecraft:temperature", -10, &[1.5, 0.0, 1.0, 0.0, 0.0, 0.0]);
        let mut max: f64 = 0.0;
        for i in 0..2000 {
            let v = n.value(i as f64 * 13.7, 0.0, i as f64 * -7.1);
            max = max.max(v.abs());
        }
        assert!(max > 0.05 && max < 3.0, "{max}");
        // Neighbouring points are close.
        let a = n.value(100.0, 0.0, 100.0);
        let b = n.value(100.25, 0.0, 100.0);
        assert!((a - b).abs() < 0.01);
        // Another seed differs.
        let other = NormalNoise::named(&Xoroshiro::from_seed(43).fork_positional(), "minecraft:temperature", -10, &[1.5, 0.0, 1.0, 0.0, 0.0, 0.0]);
        assert_ne!(a, other.value(100.0, 0.0, 100.0));
        let blended = BlendedNoise::new(&world, 0.25, 0.125, 80.0, 160.0, 8.0);
        let v = blended.value(10, 64, 10);
        assert!(v.is_finite() && v.abs() < 2.0, "{v}");
    }
}
