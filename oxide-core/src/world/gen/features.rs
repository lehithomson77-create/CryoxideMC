//! Features: ores, trees, flowers, grass, disks of sand and clay, sugar
//! cane, snow and ice. Each biome lists them per decoration step in the
//! game's data; each comes with placement rules (how many, where, at what
//! height) and a configuration (what to place).

use std::sync::Arc;

use super::rand::Xoroshiro;
use super::surface::Anchor;

#[derive(Clone, Debug)]
pub enum IntP {
    Const(i32),
    Uniform(i32, i32),
    BiasedToBottom(i32, i32),
    Clamped(Box<IntP>, i32, i32),
    Weighted(Vec<(IntP, i32)>),
}

impl IntP {
    pub fn sample(&self, r: &mut Xoroshiro) -> i32 {
        match self {
            IntP::Const(v) => *v,
            IntP::Uniform(a, b) => {
                if b < a {
                    *a
                } else {
                    r.next_int_between(*a, *b)
                }
            }
            IntP::BiasedToBottom(a, b) => {
                let span = (b - a + 1).max(1);
                let k = r.next_int_bound(span) + 1;
                a + r.next_int_bound(k)
            }
            IntP::Clamped(inner, lo, hi) => inner.sample(r).clamp(*lo, *hi),
            IntP::Weighted(list) => {
                let total: i32 = list.iter().map(|(_, w)| *w).sum();
                if total <= 0 {
                    return 0;
                }
                let mut pick = r.next_int_bound(total);
                for (v, w) in list {
                    pick -= w;
                    if pick < 0 {
                        return v.sample(r);
                    }
                }
                0
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum HeightP {
    Const(Anchor),
    Uniform(Anchor, Anchor),
    Trapezoid(Anchor, Anchor, i32),
    BiasedToBottom(Anchor, Anchor),
}

impl HeightP {
    pub fn sample(&self, r: &mut Xoroshiro, min_y: i32, height: i32) -> Option<i32> {
        let res = |a: &Anchor| a.resolve(min_y, height);
        match self {
            HeightP::Const(a) => Some(res(a)),
            HeightP::Uniform(a, b) => {
                let (lo, hi) = (res(a), res(b));
                if lo > hi {
                    None
                } else {
                    Some(r.next_int_between(lo, hi))
                }
            }
            HeightP::Trapezoid(a, b, plateau) => {
                let (lo, hi) = (res(a), res(b));
                if lo > hi {
                    return None;
                }
                let k = hi - lo;
                if *plateau >= k {
                    return Some(r.next_int_between(lo, hi));
                }
                let l = (k - plateau) / 2;
                let m = k - l;
                Some(lo + r.next_int_between(0, m) + r.next_int_between(0, l))
            }
            HeightP::BiasedToBottom(a, b) => {
                let (lo, hi) = (res(a), res(b));
                if lo > hi {
                    return None;
                }
                let span = hi - lo + 1;
                let k = r.next_int_bound(span) + 1;
                Some(lo + r.next_int_bound(k))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heightmap {
    WorldSurface,
    MotionBlocking,
    OceanFloor,
}

/// Where a block may go (block_predicate).
#[derive(Clone, Debug)]
pub enum Pred {
    True,
    Not(Box<Pred>),
    AllOf(Vec<Pred>),
    AnyOf(Vec<Pred>),
    /// Any of these block indices (`world::blocks::BLOCKS`) at the offset.
    Blocks([i32; 3], Vec<usize>),
    Air([i32; 3]),
    Replaceable([i32; 3]),
    Solid([i32; 3]),
    Water([i32; 3]),
    /// The state could stand here (plants need soil).
    Survives(u16),
}

#[derive(Clone, Debug)]
pub enum Placement {
    Count(IntP),
    Rarity(u32),
    InSquare,
    Biome,
    Height(HeightP),
    Heightmap(Heightmap),
    WaterDepth(i32),
    NoiseCount { ratio: i32, factor: f64, offset: f64 },
    NoiseThreshold { level: f64, below: i32, above: i32 },
    Offset { xz: IntP, y: IntP },
    SurfaceRelative { map: Heightmap, min: i32, max: i32 },
    Filter(Pred),
    /// Not supported: drop every position.
    Never,
}

#[derive(Clone, Debug)]
pub enum StateP {
    Simple(u16),
    Weighted(Vec<(u16, i32)>),
}

impl StateP {
    pub fn pick(&self, r: &mut Xoroshiro) -> u16 {
        match self {
            StateP::Simple(s) => *s,
            StateP::Weighted(list) => {
                let total: i32 = list.iter().map(|(_, w)| *w).sum();
                if total <= 0 {
                    return list.first().map(|e| e.0).unwrap_or(0);
                }
                let mut pick = r.next_int_bound(total);
                for (s, w) in list {
                    pick -= w;
                    if pick < 0 {
                        return *s;
                    }
                }
                list[0].0
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trunk {
    Straight,
    Giant,
    Fancy,
    Forking,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Foliage {
    Blob,
    Cone,
    Flat,
    Sphere,
    Bush,
    Wide,
}

#[derive(Clone, Debug)]
pub enum OreTarget {
    Blocks(Vec<usize>),
    State(u16),
}

#[derive(Clone, Debug)]
pub enum Feature {
    Ore { size: i32, discard: f32, targets: Vec<(OreTarget, u16)> },
    Tree { trunk_state: StateP, leaves: StateP, trunk: Trunk, base: i32, rand_a: i32, rand_b: i32, foliage: Foliage, radius: i32, foliage_height: i32 },
    Patch { tries: i32, xz: i32, y: i32, inner: Arc<Placed> },
    Block(StateP),
    Selector { options: Vec<(Arc<Placed>, f32)>, default: Arc<Placed> },
    Simple(Vec<Arc<Placed>>),
    Disk { state: StateP, radius: IntP, half_height: i32, targets: Vec<usize> },
    Column { layers: Vec<(IntP, StateP)> },
    FreezeTop,
    DesertWell,
    /// One of these saved pieces (fossils), turned at random.
    Templates(Vec<Arc<super::structure::Template>>),
    Nothing,
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub id: String,
    pub feature: Arc<Feature>,
    pub placement: Vec<Placement>,
}

/// What features need from the chunk being built.
pub trait Area {
    fn get(&self, x: i32, y: i32, z: i32) -> Option<u16>;
    fn set(&mut self, x: i32, y: i32, z: i32, state: u16);
    fn height(&self, map: Heightmap, x: i32, z: i32) -> i32;
    fn biome_has(&self, x: i32, z: i32, feature: &str) -> bool;
    fn noise(&self, x: f64, z: f64) -> f64;
    fn cold(&self, x: i32, y: i32, z: i32) -> bool;
    fn min_y(&self) -> i32;
    fn world_height(&self) -> i32;
    /// Block kind tests.
    fn is_air(&self, s: u16) -> bool;
    fn is_water(&self, s: u16) -> bool;
    fn is_solid(&self, s: u16) -> bool;
    fn is_soil(&self, s: u16) -> bool;
    fn is_replaceable(&self, s: u16) -> bool;
    fn block_index(&self, s: u16) -> usize;
    fn needs_soil(&self, s: u16) -> bool;
    fn special(&self, name: &str) -> u16;
}

impl Pred {
    pub fn test(&self, a: &dyn Area, x: i32, y: i32, z: i32) -> bool {
        let at = |o: &[i32; 3]| a.get(x + o[0], y + o[1], z + o[2]);
        match self {
            Pred::True => true,
            Pred::Not(p) => !p.test(a, x, y, z),
            Pred::AllOf(v) => v.iter().all(|p| p.test(a, x, y, z)),
            Pred::AnyOf(v) => v.iter().any(|p| p.test(a, x, y, z)),
            Pred::Blocks(o, list) => at(o).map(|s| list.contains(&a.block_index(s))).unwrap_or(false),
            Pred::Air(o) => at(o).map(|s| a.is_air(s)).unwrap_or(false),
            Pred::Replaceable(o) => at(o).map(|s| a.is_replaceable(s)).unwrap_or(false),
            Pred::Solid(o) => at(o).map(|s| a.is_solid(s)).unwrap_or(false),
            Pred::Water(o) => at(o).map(|s| a.is_water(s)).unwrap_or(false),
            Pred::Survives(s) => !a.needs_soil(*s) || a.get(x, y - 1, z).map(|b| a.is_soil(b)).unwrap_or(false),
        }
    }
}

impl Placed {
    /// Runs the placement rules from `origin`, then places at each spot.
    pub fn place(&self, a: &mut dyn Area, r: &mut Xoroshiro, origin: (i32, i32, i32)) {
        let mut spots = vec![origin];
        for m in &self.placement {
            let mut next = Vec::new();
            for &(x, y, z) in &spots {
                match m {
                    Placement::Count(n) => {
                        for _ in 0..n.sample(r).clamp(0, 256) {
                            next.push((x, y, z));
                        }
                    }
                    Placement::Rarity(chance) => {
                        if r.next_float() < 1.0 / (*chance).max(1) as f32 {
                            next.push((x, y, z));
                        }
                    }
                    Placement::InSquare => {
                        let (dx, dz) = (r.next_int_bound(16), r.next_int_bound(16));
                        next.push((x + dx, y, z + dz));
                    }
                    Placement::Biome => {
                        if a.biome_has(x, z, &self.id) {
                            next.push((x, y, z));
                        }
                    }
                    Placement::Height(h) => {
                        if let Some(ny) = h.sample(r, a.min_y(), a.world_height()) {
                            next.push((x, ny, z));
                        }
                    }
                    Placement::Heightmap(map) => {
                        let h = a.height(*map, x, z);
                        if h > a.min_y() {
                            next.push((x, h, z));
                        }
                    }
                    Placement::WaterDepth(max) => {
                        let depth = a.height(Heightmap::WorldSurface, x, z) - a.height(Heightmap::OceanFloor, x, z);
                        if depth <= *max {
                            next.push((x, y, z));
                        }
                    }
                    Placement::NoiseCount { ratio, factor, offset } => {
                        let v = a.noise(x as f64 / factor, z as f64 / factor);
                        let n = ((v + offset) * *ratio as f64).ceil().clamp(0.0, 256.0) as i32;
                        for _ in 0..n {
                            next.push((x, y, z));
                        }
                    }
                    Placement::NoiseThreshold { level, below, above } => {
                        let v = a.noise(x as f64 / 200.0, z as f64 / 200.0);
                        for _ in 0..(if v < *level { *below } else { *above }).clamp(0, 256) {
                            next.push((x, y, z));
                        }
                    }
                    Placement::Offset { xz, y: yo } => {
                        next.push((x + xz.sample(r), y + yo.sample(r), z + xz.sample(r)));
                    }
                    Placement::SurfaceRelative { map, min, max } => {
                        let d = y - a.height(*map, x, z);
                        if d >= *min && d <= *max {
                            next.push((x, y, z));
                        }
                    }
                    Placement::Filter(p) => {
                        if p.test(a, x, y, z) {
                            next.push((x, y, z));
                        }
                    }
                    Placement::Never => {}
                }
            }
            spots = next;
            if spots.is_empty() {
                return;
            }
        }
        for (x, y, z) in spots {
            place_feature(&self.feature, a, r, (x, y, z));
        }
    }
}

fn place_feature(f: &Feature, a: &mut dyn Area, r: &mut Xoroshiro, (x, y, z): (i32, i32, i32)) {
    match f {
        Feature::Ore { size, discard, targets } => ore(a, r, x, y, z, *size, *discard, targets),
        Feature::Tree { trunk_state, leaves, trunk, base, rand_a, rand_b, foliage, radius, foliage_height } => {
            let h = base + r.next_int_bound(rand_a + 1) + r.next_int_bound(rand_b + 1);
            tree(a, r, (x, y, z), trunk_state, leaves, *trunk, h, *foliage, *radius, *foliage_height);
        }
        Feature::Patch { tries, xz, y: ys, inner } => {
            for _ in 0..*tries {
                let dx = r.next_int_bound(xz + 1) - r.next_int_bound(xz + 1);
                let dy = r.next_int_bound(ys + 1) - r.next_int_bound(ys + 1);
                let dz = r.next_int_bound(xz + 1) - r.next_int_bound(xz + 1);
                inner.place(a, r, (x + dx, y + dy, z + dz));
            }
        }
        Feature::Block(sp) => {
            let s = sp.pick(r);
            let here = a.get(x, y, z);
            let ok = here.map(|h| a.is_air(h)).unwrap_or(false);
            let soil = !a.needs_soil(s) || a.get(x, y - 1, z).map(|b| a.is_soil(b)).unwrap_or(false);
            if ok && soil {
                a.set(x, y, z, s);
            }
        }
        Feature::Selector { options, default } => {
            for (p, chance) in options {
                if r.next_float() < *chance {
                    p.place(a, r, (x, y, z));
                    return;
                }
            }
            default.place(a, r, (x, y, z));
        }
        Feature::Simple(list) => {
            if !list.is_empty() {
                let i = r.next_int_bound(list.len() as i32) as usize;
                list[i].place(a, r, (x, y, z));
            }
        }
        Feature::Disk { state, radius, half_height, targets } => {
            let rad = radius.sample(r);
            let s = state.pick(r);
            for dx in -rad..=rad {
                for dz in -rad..=rad {
                    if dx * dx + dz * dz > rad * rad {
                        continue;
                    }
                    for dy in -half_height..=*half_height {
                        if let Some(b) = a.get(x + dx, y + dy, z + dz) {
                            if targets.contains(&a.block_index(b)) {
                                a.set(x + dx, y + dy, z + dz, s);
                            }
                        }
                    }
                }
            }
        }
        Feature::Column { layers } => {
            let below = a.get(x, y - 1, z);
            let first = layers.first().map(|l| l.1.pick(r)).unwrap_or(0);
            if !below.map(|b| a.is_soil(b) || !a.needs_soil(first)).unwrap_or(false) {
                return;
            }
            let mut yy = y;
            for (h, sp) in layers {
                for _ in 0..h.sample(r).clamp(0, 16) {
                    if !a.get(x, yy, z).map(|s| a.is_air(s)).unwrap_or(false) {
                        return;
                    }
                    a.set(x, yy, z, sp.pick(r));
                    yy += 1;
                }
            }
        }
        Feature::FreezeTop => {
            let (ice, snow) = (a.special("ice"), a.special("snow"));
            let (bx, bz) = (x.div_euclid(16) * 16, z.div_euclid(16) * 16);
            for lx in 0..16 {
                for lz in 0..16 {
                    let (wx, wz) = (bx + lx, bz + lz);
                    let top = a.height(Heightmap::MotionBlocking, wx, wz);
                    if !a.cold(wx, top, wz) {
                        continue;
                    }
                    let below = a.get(wx, top - 1, wz);
                    if below.map(|b| a.is_water(b)).unwrap_or(false) {
                        a.set(wx, top - 1, wz, ice);
                    } else if below.map(|b| a.is_solid(b)).unwrap_or(false) && a.get(wx, top, wz).map(|s| a.is_air(s)).unwrap_or(false) {
                        a.set(wx, top, wz, snow);
                    }
                }
            }
        }
        Feature::DesertWell => desert_well(a, x, y, z),
        Feature::Templates(list) => {
            if list.is_empty() {
                return;
            }
            let t = &list[r.next_int_bound(list.len() as i32) as usize];
            let rot = r.next_int_bound(4) as u8;
            for (p, state) in &t.blocks {
                if *state == 0 {
                    continue;
                }
                let w = super::structure::rotate_pos(*p, rot);
                a.set(x + w[0], y + w[1], z + w[2], super::structure::rotate_state(*state, rot));
            }
        }
        Feature::Nothing => {}
    }
}

/// A small sandstone well, as found in deserts.
fn desert_well(a: &mut dyn Area, x: i32, y: i32, z: i32) {
    // Must stand on sand.
    let Some(below) = a.get(x, y - 1, z) else { return };
    if a.special("sandstone") == 0 || !a.is_soil(below) {
        return;
    }
    let (stone, slab, water) = (a.special("sandstone"), a.special("sandstone_slab"), a.special("water"));
    for dx in -2..=2 {
        for dz in -2..=2 {
            a.set(x + dx, y - 1, z + dz, stone);
            let edge = dx.abs() == 2 || dz.abs() == 2;
            let center = dx.abs() + dz.abs() <= 1;
            a.set(x + dx, y, z + dz, if center { water } else { stone });
            if edge {
                a.set(x + dx, y + 1, z + dz, slab);
            } else {
                a.set(x + dx, y + 1, z + dz, 0);
            }
            for h in 2..=3 {
                a.set(x + dx, y + h, z + dz, 0);
            }
        }
    }
    for (dx, dz) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
        a.set(x + dx, y + 1, z + dz, stone);
        a.set(x + dx, y + 2, z + dz, stone);
    }
    for dx in -1..=1 {
        for dz in -1..=1 {
            a.set(x + dx, y + 3, z + dz, if dx == 0 && dz == 0 { stone } else { slab });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn ore(a: &mut dyn Area, r: &mut Xoroshiro, x: i32, y: i32, z: i32, size: i32, discard: f32, targets: &[(OreTarget, u16)]) {
    use std::f32::consts::PI;
    let f = r.next_float() * PI;
    let g = size as f32 / 8.0;
    let (sx, sz) = ((f.sin() * g) as f64, (f.cos() * g) as f64);
    let (d, e, h, j) = (x as f64 + sx, x as f64 - sx, z as f64 + sz, z as f64 - sz);
    let l = (y + r.next_int_bound(3) - 2) as f64;
    let m = (y + r.next_int_bound(3) - 2) as f64;
    for n in 0..size {
        let o = n as f64 / size as f64;
        let (px, py, pz) = (d + (e - d) * o, l + (m - l) * o, h + (j - h) * o);
        let s = r.next_double() * size as f64 / 16.0;
        let t = (((PI as f64 * o).sin() + 1.0) * s + 1.0) / 2.0;
        let (x0, x1) = ((px - t).floor() as i32, (px + t).floor() as i32);
        let (y0, y1) = ((py - t).floor() as i32, (py + t).floor() as i32);
        let (z0, z1) = ((pz - t).floor() as i32, (pz + t).floor() as i32);
        for bx in x0..=x1 {
            let dx = (bx as f64 + 0.5 - px) / t;
            for by in y0..=y1 {
                let dy = (by as f64 + 0.5 - py) / t;
                for bz in z0..=z1 {
                    let dz = (bz as f64 + 0.5 - pz) / t;
                    if dx * dx + dy * dy + dz * dz >= 1.0 {
                        continue;
                    }
                    let Some(here) = a.get(bx, by, bz) else { continue };
                    let idx = a.block_index(here);
                    let Some((_, state)) = targets.iter().find(|(t, _)| match t {
                        OreTarget::Blocks(list) => list.contains(&idx),
                        OreTarget::State(s) => *s == here,
                    }) else {
                        continue;
                    };
                    if discard > 0.0 {
                        let exposed = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                            .iter()
                            .any(|(ox, oy, oz)| a.get(bx + ox, by + oy, bz + oz).map(|s| a.is_air(s)).unwrap_or(false));
                        if exposed && r.next_float() < discard {
                            continue;
                        }
                    }
                    a.set(bx, by, bz, *state);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn tree(
    a: &mut dyn Area,
    r: &mut Xoroshiro,
    (x, y, z): (i32, i32, i32),
    trunk_state: &StateP,
    leaves: &StateP,
    trunk: Trunk,
    height: i32,
    foliage: Foliage,
    radius: i32,
    fh: i32,
) {
    // Needs soil and room.
    let Some(below) = a.get(x, y - 1, z) else { return };
    if !a.is_soil(below) {
        return;
    }
    let width = if trunk == Trunk::Giant { 2 } else { 1 };
    for dy in 0..height {
        for dx in 0..width {
            for dz in 0..width {
                match a.get(x + dx, y + dy, z + dz) {
                    Some(s) if a.is_air(s) || a.is_replaceable(s) => {}
                    _ => return,
                }
            }
        }
    }
    let dirt = a.special("dirt");
    let log = trunk_state.pick(r);
    for dx in 0..width {
        for dz in 0..width {
            a.set(x + dx, y - 1, z + dz, dirt);
            for dy in 0..height {
                a.set(x + dx, y + dy, z + dz, log);
            }
        }
    }
    let top = y + height;
    let leaf = |a: &mut dyn Area, r: &mut Xoroshiro, lx: i32, ly: i32, lz: i32| {
        if a.get(lx, ly, lz).map(|s| a.is_air(s) || a.is_replaceable(s)).unwrap_or(false) {
            let s = leaves.pick(r);
            a.set(lx, ly, lz, s);
        }
    };
    let cx = x as f64 + (width as f64 - 1.0) / 2.0;
    let cz = z as f64 + (width as f64 - 1.0) / 2.0;
    match foliage {
        Foliage::Blob | Foliage::Bush => {
            let layers = fh.max(3);
            for i in 0..layers {
                let ly = top - layers + 1 + i;
                let rad = if i >= layers - 2 { (radius - 1).max(1) } else { radius } + width - 1;
                for lx in -rad..=rad + width - 1 {
                    for lz in -rad..=rad + width - 1 {
                        let corner = (lx == -rad || lx == rad + width - 1) && (lz == -rad || lz == rad + width - 1);
                        if corner && (i == layers - 1 || r.next_int_bound(2) == 0) {
                            continue;
                        }
                        leaf(a, r, x + lx, ly, z + lz);
                    }
                }
            }
            leaf(a, r, x, top + 1, z);
        }
        Foliage::Cone => {
            let layers = fh.max(4);
            for i in 0..layers {
                let ly = top + 1 - i;
                let rad = ((i as f32 / layers as f32) * (radius as f32 + 1.0)).round() as i32 % (radius + 2);
                let rad = if i % 2 == 0 { rad.max(0) } else { (rad - 1).max(0) };
                for lx in -rad..=rad {
                    for lz in -rad..=rad {
                        if lx.abs() == rad && lz.abs() == rad && rad > 0 {
                            continue;
                        }
                        leaf(a, r, (cx + lx as f64) as i32, ly, (cz + lz as f64) as i32);
                    }
                }
            }
        }
        Foliage::Flat | Foliage::Wide => {
            let rad = radius.max(2) + if foliage == Foliage::Wide { 1 } else { 0 };
            for (ly, rr) in [(top - 1, rad), (top, rad - 1)] {
                for lx in -rr..=rr {
                    for lz in -rr..=rr {
                        if lx.abs() == rr && lz.abs() == rr {
                            continue;
                        }
                        leaf(a, r, (cx + lx as f64) as i32, ly, (cz + lz as f64) as i32);
                    }
                }
            }
        }
        Foliage::Sphere => {
            let rad = radius.max(2) as f64 + 0.5;
            let ri = rad.ceil() as i32;
            for lx in -ri..=ri {
                for ly in -ri..=ri {
                    for lz in -ri..=ri {
                        let d = (lx * lx + ly * ly + lz * lz) as f64;
                        if d <= rad * rad && (d < (rad - 1.0) * (rad - 1.0) || r.next_int_bound(3) > 0) {
                            leaf(a, r, x + lx, top - 1 + ly, z + lz);
                        }
                    }
                }
            }
        }
    }
    // Branches for big trees.
    if matches!(trunk, Trunk::Fancy | Trunk::Forking) && height > 5 {
        let (bx, bz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][r.next_int_bound(4) as usize];
        let by = y + height - 2 - r.next_int_bound(2);
        a.set(x + bx, by, z + bz, log);
        a.set(x + bx * 2, by + 1, z + bz * 2, log);
        for lx in -1..=1 {
            for lz in -1..=1 {
                leaf(a, r, x + bx * 2 + lx, by + 2, z + bz * 2 + lz);
            }
        }
    }
}
