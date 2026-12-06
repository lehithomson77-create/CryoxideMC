//! The random number generators world generation is built on: the
//! Xoroshiro128++ generator the game seeds its noises with, position-based
//! forks of it, and an MD5 digest used to turn names ("minecraft:terrain")
//! into seeds. Written from the published descriptions of these algorithms.

const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
const SILVER: u64 = 0x6A09_E667_F3BC_C909;

fn mix_stafford13(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A 64-bit seed stretched to the generator's 128 bits.
pub fn upgrade_seed(seed: u64) -> (u64, u64) {
    let lo = seed ^ SILVER;
    let hi = lo.wrapping_add(GOLDEN);
    (mix_stafford13(lo), mix_stafford13(hi))
}

#[derive(Clone, Debug)]
pub struct Xoroshiro {
    lo: u64,
    hi: u64,
}

impl Xoroshiro {
    pub fn new(lo: u64, hi: u64) -> Self {
        if lo == 0 && hi == 0 {
            Xoroshiro { lo: GOLDEN, hi: SILVER }
        } else {
            Xoroshiro { lo, hi }
        }
    }

    pub fn from_seed(seed: u64) -> Self {
        let (lo, hi) = upgrade_seed(seed);
        Self::new(lo, hi)
    }

    pub fn set_seed(&mut self, seed: u64) {
        *self = Self::from_seed(seed);
    }

    pub fn next_u64(&mut self) -> u64 {
        let (l, h) = (self.lo, self.hi);
        let out = l.wrapping_add(h).rotate_left(17).wrapping_add(l);
        let h = h ^ l;
        self.lo = l.rotate_left(49) ^ h ^ (h << 21);
        self.hi = h.rotate_left(28);
        out
    }

    pub fn next_long(&mut self) -> i64 {
        self.next_u64() as i64
    }

    pub fn next_int(&mut self) -> i32 {
        self.next_u64() as i32
    }

    /// A number in 0..bound, without bias (Lemire's method, as the game does).
    pub fn next_int_bound(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        let bound = bound as u64;
        let mut r = (self.next_u64() as u32) as u64;
        let mut m = r * bound;
        let mut low = m & 0xFFFF_FFFF;
        if low < bound {
            let t = (bound.wrapping_neg() & 0xFFFF_FFFF) % bound;
            while low < t {
                r = (self.next_u64() as u32) as u64;
                m = r * bound;
                low = m & 0xFFFF_FFFF;
            }
        }
        (m >> 32) as i32
    }

    pub fn next_int_between(&mut self, min: i32, max: i32) -> i32 {
        min + self.next_int_bound(max - min + 1)
    }

    pub fn next_double(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    pub fn next_float(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / (1u32 << 24) as f32)
    }

    pub fn next_bool(&mut self) -> bool {
        self.next_u64() & 1 != 0
    }

    pub fn consume(&mut self, n: usize) {
        for _ in 0..n {
            self.next_u64();
        }
    }

    /// A factory for generators tied to positions or names.
    pub fn fork_positional(&mut self) -> Positional {
        Positional { lo: self.next_u64(), hi: self.next_u64() }
    }
}

/// Makes generators from a position or a name, all from one seed.
#[derive(Clone, Copy, Debug)]
pub struct Positional {
    lo: u64,
    hi: u64,
}

/// The game's seed for a block position.
pub fn position_seed(x: i32, y: i32, z: i32) -> i64 {
    let mut l = (x as i64).wrapping_mul(3_129_871) ^ (z as i64).wrapping_mul(116_129_781) ^ y as i64;
    l = l.wrapping_mul(l).wrapping_mul(42_317_861).wrapping_add(l.wrapping_mul(11));
    l >> 16
}

impl Positional {
    pub fn at(&self, x: i32, y: i32, z: i32) -> Xoroshiro {
        Xoroshiro::new(position_seed(x, y, z) as u64 ^ self.lo, self.hi)
    }

    pub fn from_hash_of(&self, name: &str) -> Xoroshiro {
        let d = md5(name.as_bytes());
        let a = u64::from_be_bytes(d[0..8].try_into().unwrap());
        let b = u64::from_be_bytes(d[8..16].try_into().unwrap());
        Xoroshiro::new(a ^ self.lo, b ^ self.hi)
    }
}

/// Java's old linear congruential generator (still used for some
/// decorations and the "legacy" random of a few features).
#[derive(Clone, Debug)]
pub struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    const MUL: u64 = 0x5_DEEC_E66D;

    pub fn new(seed: i64) -> Self {
        JavaRandom { seed: (seed as u64 ^ Self::MUL) & ((1 << 48) - 1) }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(Self::MUL).wrapping_add(0xB)) & ((1 << 48) - 1);
        (self.seed >> (48 - bits)) as i64 as i32
    }

    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    pub fn next_int_bound(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        if bound & (bound - 1) == 0 {
            return ((bound as i64 * self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if bits - val + (bound - 1) >= 0 {
                return val;
            }
        }
    }

    pub fn next_long(&mut self) -> i64 {
        ((self.next(32) as i64) << 32).wrapping_add(self.next(32) as i64)
    }

    pub fn next_double(&mut self) -> f64 {
        (((self.next(26) as i64) << 27) + self.next(27) as i64) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }
}

/// MD5 (RFC 1321).
pub fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11,
        16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0) = (0x6745_2301u32, 0xEFCD_AB89u32, 0x98BA_DCFEu32, 0x1032_5476u32);
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend(bit_len.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(d: [u8; 16]) -> String {
        d.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn md5_vectors() {
        assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(md5(b"The quick brown fox jumps over the lazy dog")), "9e107d9d372bb6826bd81d3542a419d6");
    }

    #[test]
    fn java_random_matches_java() {
        // new java.util.Random(42).nextInt() == -1170105035
        let mut r = JavaRandom::new(42);
        assert_eq!(r.next_int(), -1_170_105_035);
        // new Random(42) then nextInt(10) twice: 0, 3
        let mut r = JavaRandom::new(42);
        assert_eq!(r.next_int_bound(10), 0);
        assert_eq!(r.next_int_bound(10), 3);
    }

    #[test]
    fn xoroshiro_is_repeatable_and_bounded() {
        let mut a = Xoroshiro::from_seed(1234);
        let mut b = Xoroshiro::from_seed(1234);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        for _ in 0..1000 {
            let v = a.next_int_bound(7);
            assert!((0..7).contains(&v));
            let d = a.next_double();
            assert!((0.0..1.0).contains(&d));
        }
        let p = Xoroshiro::from_seed(5).fork_positional();
        assert_eq!(p.from_hash_of("minecraft:terrain").next_u64(), p.from_hash_of("minecraft:terrain").next_u64());
        assert_ne!(p.at(0, 0, 0).next_u64(), p.at(1, 0, 0).next_u64());
    }
}
