//! Density functions: the formulas, written in the game's data files, that
//! say how solid the world is at each point (above zero: ground). They're
//! trees of noises, splines and arithmetic. Some parts are worked out only
//! at the corners of 4×8×4 cells and smoothly filled in between, as the
//! game does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::noise::{BlendedNoise, NormalNoise};

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

pub fn new_id() -> usize {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

pub type D = Arc<Df>;

#[derive(Clone)]
pub enum SplineValue {
    Const(f32),
    Spline(Arc<Spline>),
}

#[derive(Clone)]
pub struct Spline {
    pub coordinate: D,
    pub locations: Vec<f32>,
    pub values: Vec<SplineValue>,
    pub derivatives: Vec<f32>,
}

#[derive(Clone)]
pub enum Df {
    Const(f64),
    Add(D, D),
    Mul(D, D),
    Min(D, D),
    Max(D, D),
    Abs(D),
    Square(D),
    Cube(D),
    HalfNegative(D),
    QuarterNegative(D),
    Squeeze(D),
    Invert(D),
    Clamp(D, f64, f64),
    YGradient { from_y: i32, to_y: i32, from_value: f64, to_value: f64 },
    Noise { noise: Arc<NormalNoise>, xz: f64, y: f64 },
    ShiftedNoise { sx: D, sy: D, sz: D, xz: f64, y: f64, noise: Arc<NormalNoise> },
    ShiftA(Arc<NormalNoise>),
    ShiftB(Arc<NormalNoise>),
    Shift(Arc<NormalNoise>),
    RangeChoice { input: D, min: f64, max: f64, inside: D, outside: D },
    Spline(Arc<Spline>),
    /// Rarity kind 1 (tunnels) or 2 (caves).
    WeirdScaled { input: D, noise: Arc<NormalNoise>, kind: u8 },
    Interpolated(D, usize),
    FlatCache(D, usize),
    Cache2d(D, usize),
    /// cache_once, cache_all_in_cell: no effect on the value.
    Pass(D),
    BlendDensity(D),
    Blended(Arc<BlendedNoise>),
    EndIslands,
}

impl Df {
    pub fn constant(v: f64) -> D {
        Arc::new(Df::Const(v))
    }
}

/// Values worked out at the corners of each cell of a chunk, for the
/// `interpolated` parts.
pub struct CellGrid {
    pub origin_x: i32,
    pub origin_z: i32,
    pub min_y: i32,
    pub cell_w: i32,
    pub cell_h: i32,
    pub nx: usize,
    pub ny: usize,
    /// Per interpolated node: corner values, [x][z][y].
    pub grids: HashMap<usize, Vec<f64>>,
}

impl CellGrid {
    fn lookup(&self, id: usize, x: i32, y: i32, z: i32) -> Option<f64> {
        let g = self.grids.get(&id)?;
        let (lx, ly, lz) = (x - self.origin_x, y - self.min_y, z - self.origin_z);
        if lx < 0 || lz < 0 || ly < 0 {
            return None;
        }
        let (cx, cy, cz) = ((lx / self.cell_w) as usize, (ly / self.cell_h) as usize, (lz / self.cell_w) as usize);
        if cx + 1 >= self.nx || cz + 1 >= self.nx || cy + 1 >= self.ny {
            return None;
        }
        let (fx, fy, fz) = (
            (lx % self.cell_w) as f64 / self.cell_w as f64,
            (ly % self.cell_h) as f64 / self.cell_h as f64,
            (lz % self.cell_w) as f64 / self.cell_w as f64,
        );
        let at = |x: usize, y: usize, z: usize| g[(x * self.nx + z) * self.ny + y];
        let lerp = |t: f64, a: f64, b: f64| a + t * (b - a);
        let c00 = lerp(fx, at(cx, cy, cz), at(cx + 1, cy, cz));
        let c10 = lerp(fx, at(cx, cy + 1, cz), at(cx + 1, cy + 1, cz));
        let c01 = lerp(fx, at(cx, cy, cz + 1), at(cx + 1, cy, cz + 1));
        let c11 = lerp(fx, at(cx, cy + 1, cz + 1), at(cx + 1, cy + 1, cz + 1));
        Some(lerp(fz, lerp(fy, c00, c10), lerp(fy, c01, c11)))
    }
}

/// What an evaluation remembers: 2D caches and the cell grid.
#[derive(Default)]
pub struct Ctx<'a> {
    cache: RefCell<HashMap<(usize, i32, i32), f64>>,
    pub grid: Option<&'a CellGrid>,
}

impl<'a> Ctx<'a> {
    pub fn new(grid: Option<&'a CellGrid>) -> Self {
        Ctx { cache: RefCell::new(HashMap::new()), grid }
    }
}

fn clamped_map(v: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    c + t * (d - c)
}

impl Spline {
    pub fn eval(&self, x: i32, y: i32, z: i32, ctx: &Ctx) -> f32 {
        let f = self.coordinate.eval(x, y, z, ctx) as f32;
        let n = self.locations.len();
        if n == 0 {
            return 0.0;
        }
        // The last location not after f (−1 if f is before them all).
        let i = self.locations.partition_point(|l| *l <= f) as isize - 1;
        let value = |k: usize| match &self.values[k] {
            SplineValue::Const(c) => *c,
            SplineValue::Spline(s) => s.eval(x, y, z, ctx),
        };
        let extend = |k: usize| {
            let v = value(k);
            let d = self.derivatives[k];
            if d == 0.0 {
                v
            } else {
                v + d * (f - self.locations[k])
            }
        };
        if i < 0 {
            return extend(0);
        }
        let i = i as usize;
        if i == n - 1 {
            return extend(n - 1);
        }
        let (g, h) = (self.locations[i], self.locations[i + 1]);
        let k = (f - g) / (h - g);
        let (p, q) = (value(i), value(i + 1));
        let (dn, d1) = (self.derivatives[i], self.derivatives[i + 1]);
        let r = dn * (h - g) - (q - p);
        let s = -d1 * (h - g) + (q - p);
        let lerp = |t: f32, a: f32, b: f32| a + t * (b - a);
        lerp(k, p, q) + k * (1.0 - k) * lerp(k, r, s)
    }
}

impl Df {
    pub fn eval(&self, x: i32, y: i32, z: i32, ctx: &Ctx) -> f64 {
        match self {
            Df::Const(v) => *v,
            Df::Add(a, b) => a.eval(x, y, z, ctx) + b.eval(x, y, z, ctx),
            Df::Mul(a, b) => {
                let av = a.eval(x, y, z, ctx);
                if av == 0.0 {
                    0.0
                } else {
                    av * b.eval(x, y, z, ctx)
                }
            }
            Df::Min(a, b) => a.eval(x, y, z, ctx).min(b.eval(x, y, z, ctx)),
            Df::Max(a, b) => a.eval(x, y, z, ctx).max(b.eval(x, y, z, ctx)),
            Df::Abs(a) => a.eval(x, y, z, ctx).abs(),
            Df::Square(a) => {
                let v = a.eval(x, y, z, ctx);
                v * v
            }
            Df::Cube(a) => {
                let v = a.eval(x, y, z, ctx);
                v * v * v
            }
            Df::HalfNegative(a) => {
                let v = a.eval(x, y, z, ctx);
                if v > 0.0 {
                    v
                } else {
                    v * 0.5
                }
            }
            Df::QuarterNegative(a) => {
                let v = a.eval(x, y, z, ctx);
                if v > 0.0 {
                    v
                } else {
                    v * 0.25
                }
            }
            Df::Squeeze(a) => {
                let c = a.eval(x, y, z, ctx).clamp(-1.0, 1.0);
                c / 2.0 - c * c * c / 24.0
            }
            Df::Invert(a) => 1.0 / a.eval(x, y, z, ctx),
            Df::Clamp(a, lo, hi) => a.eval(x, y, z, ctx).clamp(*lo, *hi),
            Df::YGradient { from_y, to_y, from_value, to_value } => clamped_map(y as f64, *from_y as f64, *to_y as f64, *from_value, *to_value),
            Df::Noise { noise, xz, y: ys } => noise.value(x as f64 * xz, y as f64 * ys, z as f64 * xz),
            Df::ShiftedNoise { sx, sy, sz, xz, y: ys, noise } => {
                let dx = x as f64 * xz + sx.eval(x, y, z, ctx);
                let dy = y as f64 * ys + sy.eval(x, y, z, ctx);
                let dz = z as f64 * xz + sz.eval(x, y, z, ctx);
                noise.value(dx, dy, dz)
            }
            Df::ShiftA(n) => n.value(x as f64 * 0.25, 0.0, z as f64 * 0.25) * 4.0,
            Df::ShiftB(n) => n.value(z as f64 * 0.25, x as f64 * 0.25, 0.0) * 4.0,
            Df::Shift(n) => n.value(x as f64 * 0.25, y as f64 * 0.25, z as f64 * 0.25) * 4.0,
            Df::RangeChoice { input, min, max, inside, outside } => {
                let v = input.eval(x, y, z, ctx);
                if v >= *min && v < *max {
                    inside.eval(x, y, z, ctx)
                } else {
                    outside.eval(x, y, z, ctx)
                }
            }
            Df::Spline(s) => s.eval(x, y, z, ctx) as f64,
            Df::WeirdScaled { input, noise, kind } => {
                let v = input.eval(x, y, z, ctx);
                let rarity = if *kind == 1 {
                    if v < -0.5 {
                        0.75
                    } else if v < 0.0 {
                        1.0
                    } else if v < 0.5 {
                        1.5
                    } else {
                        2.0
                    }
                } else if v < -0.75 {
                    0.5
                } else if v < -0.5 {
                    0.75
                } else if v < 0.5 {
                    1.0
                } else if v < 0.75 {
                    2.0
                } else {
                    3.0
                };
                rarity * noise.value(x as f64 / rarity, y as f64 / rarity, z as f64 / rarity).abs()
            }
            Df::Interpolated(a, id) => match ctx.grid.and_then(|g| g.lookup(*id, x, y, z)) {
                Some(v) => v,
                None => a.eval(x, y, z, ctx),
            },
            Df::FlatCache(a, id) => {
                let (qx, qz) = ((x >> 2) << 2, (z >> 2) << 2);
                if let Some(v) = ctx.cache.borrow().get(&(*id, qx, qz)) {
                    return *v;
                }
                let v = a.eval(qx, 0, qz, ctx);
                ctx.cache.borrow_mut().insert((*id, qx, qz), v);
                v
            }
            Df::Cache2d(a, id) => {
                if let Some(v) = ctx.cache.borrow().get(&(*id, x, z)) {
                    return *v;
                }
                let v = a.eval(x, y, z, ctx);
                ctx.cache.borrow_mut().insert((*id, x, z), v);
                v
            }
            Df::Pass(a) | Df::BlendDensity(a) => a.eval(x, y, z, ctx),
            Df::Blended(b) => b.value(x, y, z),
            Df::EndIslands => end_islands(x, z),
        }
    }

    /// Every `interpolated` node inside (each once).
    pub fn interpolated_nodes(self: &Arc<Self>, out: &mut Vec<(usize, D)>, seen: &mut std::collections::HashSet<usize>) {
        let ptr = Arc::as_ptr(self) as usize;
        if !seen.insert(ptr) {
            return;
        }
        match self.as_ref() {
            Df::Interpolated(a, id) => {
                out.push((*id, a.clone()));
                a.interpolated_nodes(out, seen);
            }
            Df::Add(a, b) | Df::Mul(a, b) | Df::Min(a, b) | Df::Max(a, b) => {
                a.interpolated_nodes(out, seen);
                b.interpolated_nodes(out, seen);
            }
            Df::Abs(a) | Df::Square(a) | Df::Cube(a) | Df::HalfNegative(a) | Df::QuarterNegative(a) | Df::Squeeze(a) | Df::Invert(a)
            | Df::Clamp(a, _, _) | Df::FlatCache(a, _) | Df::Cache2d(a, _) | Df::Pass(a) | Df::BlendDensity(a) => a.interpolated_nodes(out, seen),
            Df::ShiftedNoise { sx, sy, sz, .. } => {
                sx.interpolated_nodes(out, seen);
                sy.interpolated_nodes(out, seen);
                sz.interpolated_nodes(out, seen);
            }
            Df::RangeChoice { input, inside, outside, .. } => {
                input.interpolated_nodes(out, seen);
                inside.interpolated_nodes(out, seen);
                outside.interpolated_nodes(out, seen);
            }
            Df::WeirdScaled { input, .. } => input.interpolated_nodes(out, seen),
            Df::Spline(s) => spline_nodes(s, out, seen),
            _ => {}
        }
    }
}

fn spline_nodes(s: &Spline, out: &mut Vec<(usize, D)>, seen: &mut std::collections::HashSet<usize>) {
    s.coordinate.interpolated_nodes(out, seen);
    for v in &s.values {
        if let SplineValue::Spline(inner) = v {
            spline_nodes(inner, out, seen);
        }
    }
}

/// Builds the corner grids for a chunk at (`cx`, `cz`).
pub fn build_grid(root: &[D], cx: i32, cz: i32, min_y: i32, height: i32, cell_w: i32, cell_h: i32) -> CellGrid {
    let mut nodes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in root {
        r.interpolated_nodes(&mut nodes, &mut seen);
    }
    let nx = (16 / cell_w) as usize + 1;
    let ny = (height / cell_h) as usize + 1;
    let (ox, oz) = (cx * 16, cz * 16);
    let ctx = Ctx::new(None);
    let mut grids = HashMap::new();
    for (id, child) in nodes {
        let mut g = vec![0.0; nx * nx * ny];
        for gx in 0..nx {
            for gz in 0..nx {
                for gy in 0..ny {
                    g[(gx * nx + gz) * ny + gy] =
                        child.eval(ox + gx as i32 * cell_w, min_y + gy as i32 * cell_h, oz + gz as i32 * cell_w, &ctx);
                }
            }
        }
        grids.insert(id, g);
    }
    CellGrid { origin_x: ox, origin_z: oz, min_y, cell_w, cell_h, nx, ny, grids }
}

/// The End's floating islands (from the game's described formula).
/// The End's islands at a column. It only changes every 8 blocks and is
/// slow to work out, so recent answers are kept.
fn end_islands(x: i32, z: i32) -> f64 {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static SEEN: RefCell<HashMap<(i32, i32), f64>> = RefCell::new(HashMap::new());
    }
    let key = (x / 8, z / 8);
    if let Some(v) = SEEN.with(|m| m.borrow().get(&key).copied()) {
        return v;
    }
    let v = end_islands_uncached(x, z);
    SEEN.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 65536 {
            m.clear();
        }
        m.insert(key, v);
    });
    v
}

pub fn end_islands_at(x: i32, z: i32) -> f64 {
    end_islands(x, z)
}

fn end_islands_uncached(x: i32, z: i32) -> f64 {
    let (i, j) = (x / 8, z / 8);
    let k = i / 2;
    let l = j / 2;
    let m = i % 2;
    let n = j % 2;
    let mut f = (100.0 - ((i * i + j * j) as f32).sqrt() * 8.0).clamp(-100.0, 80.0);
    for o in -12..=12 {
        for p in -12..=12 {
            let q = (k + o) as i64;
            let r = (l + p) as i64;
            if q * q + r * r > 4096 {
                let s = (((q as f32 * 3.2 + r as f32 * 1.7).sin() * 43758.547).fract().abs() * 12.0) + 9.0;
                if ((q * 37 + r * 91) & 7) == 0 {
                    let g = (m - o * 2) as f32;
                    let h = (n - p * 2) as f32;
                    let t = (100.0 - (g * g + h * h).sqrt() * s).clamp(-100.0, 80.0);
                    f = f.max(t);
                }
            }
        }
    }
    (f as f64 - 8.0) / 128.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_and_spline() {
        let a = Df::constant(2.0);
        let b = Arc::new(Df::YGradient { from_y: 0, to_y: 100, from_value: 1.0, to_value: -1.0 });
        let sum = Df::Add(a.clone(), b.clone());
        let ctx = Ctx::default();
        assert_eq!(sum.eval(0, 50, 0, &ctx), 2.0);
        assert_eq!(Df::Squeeze(Df::constant(2.0)).eval(0, 0, 0, &ctx), 0.5 - 1.0 / 24.0);
        let s = Spline {
            coordinate: b,
            locations: vec![-1.0, 0.0, 1.0],
            values: vec![SplineValue::Const(0.0), SplineValue::Const(1.0), SplineValue::Const(0.0)],
            derivatives: vec![0.0, 0.0, 0.0],
        };
        let ctx = Ctx::default();
        assert!((s.eval(0, 50, 0, &ctx) - 1.0).abs() < 1e-6);
        assert!((s.eval(0, 0, 0, &ctx)).abs() < 1e-6);
        assert!((s.eval(0, 100, 0, &ctx)).abs() < 1e-6);
    }

    #[test]
    fn interpolation_matches_corners_and_blends_between() {
        let id = new_id();
        let inner = Arc::new(Df::YGradient { from_y: -64, to_y: 320, from_value: 0.0, to_value: 384.0 });
        let root: D = Arc::new(Df::Interpolated(inner, id));
        let grid = build_grid(&[root.clone()], 0, 0, -64, 384, 4, 8);
        let ctx = Ctx::new(Some(&grid));
        // A straight ramp interpolates exactly.
        assert!((root.eval(3, 13, 5, &ctx) - 77.0).abs() < 1e-9);
        assert!((root.eval(0, -64, 0, &ctx)).abs() < 1e-9);
    }
}
