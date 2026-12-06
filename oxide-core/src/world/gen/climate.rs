//! Choosing biomes. Six climate values (temperature, humidity,
//! continentalness, erosion, depth, weirdness) come from the world's noise
//! settings; this table says which biome each climate gets, laid out the
//! way the game's overworld is known to be (oceans offshore, rivers in
//! valleys, peaks on the highest ground, deserts where it's hot and dry…).
//! The nearest entry wins.

/// A range of one climate value, in ten-thousandths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub min: i64,
    pub max: i64,
}

fn q(v: f32) -> i64 {
    (v * 10000.0) as i64
}

fn span(a: f32, b: f32) -> Span {
    Span { min: q(a), max: q(b) }
}

fn join(a: Span, b: Span) -> Span {
    Span { min: a.min, max: b.max }
}

fn point(v: f32) -> Span {
    Span { min: q(v), max: q(v) }
}

impl Span {
    fn distance(&self, v: i64) -> i64 {
        if v < self.min {
            self.min - v
        } else if v > self.max {
            v - self.max
        } else {
            0
        }
    }
}

/// One entry: temperature, humidity, continentalness, erosion, depth,
/// weirdness, offset, and the biome.
#[derive(Clone, Debug)]
pub struct Entry {
    pub params: [Span; 6],
    pub offset: i64,
    pub biome: &'static str,
}

/// A point's climate, each value in ten-thousandths.
#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub temperature: i64,
    pub humidity: i64,
    pub continentalness: i64,
    pub erosion: i64,
    pub depth: i64,
    pub weirdness: i64,
}

impl Target {
    pub fn new(t: f64, h: f64, c: f64, e: f64, d: f64, w: f64) -> Self {
        let q = |v: f64| (v as f32 * 10000.0) as i64;
        Target { temperature: q(t), humidity: q(h), continentalness: q(c), erosion: q(e), depth: q(d), weirdness: q(w) }
    }
}

const NONE: &str = "";

const OCEANS: [[&str; 5]; 2] = [
    ["deep_frozen_ocean", "deep_cold_ocean", "deep_ocean", "deep_lukewarm_ocean", "warm_ocean"],
    ["frozen_ocean", "cold_ocean", "ocean", "lukewarm_ocean", "warm_ocean"],
];
const MIDDLE: [[&str; 5]; 5] = [
    ["snowy_plains", "snowy_plains", "snowy_plains", "snowy_taiga", "taiga"],
    ["plains", "plains", "forest", "taiga", "old_growth_spruce_taiga"],
    ["flower_forest", "plains", "forest", "birch_forest", "dark_forest"],
    ["savanna", "savanna", "forest", "jungle", "jungle"],
    ["desert", "desert", "desert", "desert", "desert"],
];
const MIDDLE_VARIANT: [[&str; 5]; 5] = [
    ["ice_spikes", NONE, "snowy_taiga", NONE, NONE],
    [NONE, NONE, NONE, NONE, "old_growth_pine_taiga"],
    ["sunflower_plains", NONE, NONE, "old_growth_birch_forest", NONE],
    [NONE, NONE, "plains", "sparse_jungle", "bamboo_jungle"],
    [NONE, NONE, NONE, NONE, NONE],
];
const PLATEAU: [[&str; 5]; 5] = [
    ["snowy_plains", "snowy_plains", "snowy_plains", "snowy_taiga", "snowy_taiga"],
    ["meadow", "meadow", "forest", "taiga", "old_growth_spruce_taiga"],
    ["meadow", "meadow", "meadow", "meadow", "dark_forest"],
    ["savanna_plateau", "savanna_plateau", "forest", "forest", "jungle"],
    ["badlands", "badlands", "badlands", "wooded_badlands", "wooded_badlands"],
];
const PLATEAU_VARIANT: [[&str; 5]; 5] = [
    ["ice_spikes", NONE, NONE, NONE, NONE],
    ["cherry_grove", NONE, "meadow", "meadow", "old_growth_pine_taiga"],
    ["cherry_grove", "cherry_grove", "forest", "birch_forest", NONE],
    [NONE, NONE, NONE, NONE, NONE],
    ["eroded_badlands", "eroded_badlands", NONE, NONE, NONE],
];
const SHATTERED: [[&str; 5]; 5] = [
    ["windswept_gravelly_hills", "windswept_gravelly_hills", "windswept_hills", "windswept_forest", "windswept_forest"],
    ["windswept_gravelly_hills", "windswept_gravelly_hills", "windswept_hills", "windswept_forest", "windswept_forest"],
    ["windswept_hills", "windswept_hills", "windswept_hills", "windswept_forest", "windswept_forest"],
    [NONE, NONE, NONE, NONE, NONE],
    [NONE, NONE, NONE, NONE, NONE],
];

struct Builder {
    out: Vec<Entry>,
    temps: [Span; 5],
    hums: [Span; 5],
    eros: [Span; 7],
    full: Span,
    frozen: Span,
    unfrozen: Span,
    mushroom: Span,
    deep_ocean: Span,
    ocean: Span,
    coast: Span,
    inland: Span,
    near: Span,
    mid: Span,
    far: Span,
}

impl Builder {
    fn new() -> Self {
        let temps = [span(-1.0, -0.45), span(-0.45, -0.15), span(-0.15, 0.2), span(0.2, 0.55), span(0.55, 1.0)];
        Builder {
            out: Vec::new(),
            temps,
            hums: [span(-1.0, -0.35), span(-0.35, -0.1), span(-0.1, 0.1), span(0.1, 0.3), span(0.3, 1.0)],
            eros: [
                span(-1.0, -0.78),
                span(-0.78, -0.375),
                span(-0.375, -0.2225),
                span(-0.2225, 0.05),
                span(0.05, 0.45),
                span(0.45, 0.55),
                span(0.55, 1.0),
            ],
            full: span(-1.0, 1.0),
            frozen: temps[0],
            unfrozen: join(temps[1], temps[4]),
            mushroom: span(-1.2, -1.05),
            deep_ocean: span(-1.05, -0.455),
            ocean: span(-0.455, -0.19),
            coast: span(-0.19, -0.11),
            inland: span(-0.11, 0.55),
            near: span(-0.11, 0.03),
            mid: span(0.03, 0.3),
            far: span(0.3, 1.0),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn surface(&mut self, t: Span, h: Span, c: Span, e: Span, w: Span, offset: f32, biome: &'static str) {
        for depth in [point(0.0), point(1.0)] {
            self.out.push(Entry { params: [t, h, c, e, depth, w], offset: q(offset), biome });
        }
    }

    fn underground(&mut self, t: Span, h: Span, c: Span, e: Span, w: Span, biome: &'static str) {
        self.out.push(Entry { params: [t, h, c, e, span(0.2, 0.9), w], offset: 0, biome });
    }

    fn bottom(&mut self, t: Span, h: Span, c: Span, e: Span, w: Span, biome: &'static str) {
        self.out.push(Entry { params: [t, h, c, e, point(1.1), w], offset: 0, biome });
    }

    fn middle(&self, i: usize, j: usize, w: Span) -> &'static str {
        if w.max < 0 {
            MIDDLE[i][j]
        } else if MIDDLE_VARIANT[i][j].is_empty() {
            MIDDLE[i][j]
        } else {
            MIDDLE_VARIANT[i][j]
        }
    }

    fn middle_or_badlands(&self, i: usize, j: usize, w: Span) -> &'static str {
        if i == 4 {
            self.badlands(j, w)
        } else {
            self.middle(i, j, w)
        }
    }

    fn middle_badlands_or_slope(&self, i: usize, j: usize, w: Span) -> &'static str {
        if i == 0 {
            self.slope(i, j, w)
        } else {
            self.middle_or_badlands(i, j, w)
        }
    }

    fn windswept_savanna(&self, i: usize, j: usize, w: Span, b: &'static str) -> &'static str {
        if i > 1 && j < 4 && w.max >= 0 {
            "windswept_savanna"
        } else {
            b
        }
    }

    fn shattered_coast(&self, i: usize, j: usize, w: Span) -> &'static str {
        let b = if w.max >= 0 { self.middle(i, j, w) } else { self.beach(i) };
        self.windswept_savanna(i, j, w, b)
    }

    fn beach(&self, i: usize) -> &'static str {
        match i {
            0 => "snowy_beach",
            4 => "desert",
            _ => "beach",
        }
    }

    fn badlands(&self, j: usize, w: Span) -> &'static str {
        if j < 2 {
            if w.max < 0 {
                "badlands"
            } else {
                "eroded_badlands"
            }
        } else if j < 3 {
            "badlands"
        } else {
            "wooded_badlands"
        }
    }

    fn plateau(&self, i: usize, j: usize, w: Span) -> &'static str {
        if w.max >= 0 && !PLATEAU_VARIANT[i][j].is_empty() {
            PLATEAU_VARIANT[i][j]
        } else {
            PLATEAU[i][j]
        }
    }

    fn peak(&self, i: usize, j: usize, w: Span) -> &'static str {
        if i <= 2 {
            if w.max < 0 {
                "jagged_peaks"
            } else {
                "frozen_peaks"
            }
        } else if i == 3 {
            "stony_peaks"
        } else {
            self.badlands(j, w)
        }
    }

    fn slope(&self, i: usize, j: usize, w: Span) -> &'static str {
        if i >= 3 {
            self.plateau(i, j, w)
        } else if j <= 1 {
            "snowy_slopes"
        } else {
            "grove"
        }
    }

    fn shattered(&self, i: usize, j: usize, w: Span) -> &'static str {
        if SHATTERED[i][j].is_empty() {
            self.middle(i, j, w)
        } else {
            SHATTERED[i][j]
        }
    }

    fn off_coast(&mut self) {
        let (full, mushroom, deep, ocean) = (self.full, self.mushroom, self.deep_ocean, self.ocean);
        self.surface(full, full, mushroom, full, full, 0.0, "mushroom_fields");
        for i in 0..5 {
            let t = self.temps[i];
            self.surface(t, full, deep, full, full, 0.0, OCEANS[0][i]);
            self.surface(t, full, ocean, full, full, 0.0, OCEANS[1][i]);
        }
    }

    fn peaks(&mut self, w: Span) {
        let (coast, near, mid, far, e) = (self.coast, self.near, self.mid, self.far, self.eros);
        for i in 0..5 {
            for j in 0..5 {
                let (t, h) = (self.temps[i], self.hums[j]);
                let middle = self.middle(i, j, w);
                let mob = self.middle_or_badlands(i, j, w);
                let mobs = self.middle_badlands_or_slope(i, j, w);
                let plateau = self.plateau(i, j, w);
                let shattered = self.shattered(i, j, w);
                let sws = self.windswept_savanna(i, j, w, shattered);
                let peak = self.peak(i, j, w);
                self.surface(t, h, join(coast, far), e[0], w, 0.0, peak);
                self.surface(t, h, join(coast, near), e[1], w, 0.0, mobs);
                self.surface(t, h, join(mid, far), e[1], w, 0.0, peak);
                self.surface(t, h, join(coast, near), join(e[2], e[3]), w, 0.0, middle);
                self.surface(t, h, join(mid, far), e[2], w, 0.0, plateau);
                self.surface(t, h, mid, e[3], w, 0.0, mob);
                self.surface(t, h, far, e[3], w, 0.0, plateau);
                self.surface(t, h, join(coast, far), e[4], w, 0.0, middle);
                self.surface(t, h, join(coast, near), e[5], w, 0.0, sws);
                self.surface(t, h, join(mid, far), e[5], w, 0.0, shattered);
                self.surface(t, h, join(coast, far), e[6], w, 0.0, middle);
            }
        }
    }

    fn high(&mut self, w: Span) {
        let (coast, near, mid, far, e) = (self.coast, self.near, self.mid, self.far, self.eros);
        for i in 0..5 {
            for j in 0..5 {
                let (t, h) = (self.temps[i], self.hums[j]);
                let middle = self.middle(i, j, w);
                let mob = self.middle_or_badlands(i, j, w);
                let mobs = self.middle_badlands_or_slope(i, j, w);
                let plateau = self.plateau(i, j, w);
                let shattered = self.shattered(i, j, w);
                let sws = self.windswept_savanna(i, j, w, middle);
                let slope = self.slope(i, j, w);
                let peak = self.peak(i, j, w);
                self.surface(t, h, coast, join(e[0], e[1]), w, 0.0, middle);
                self.surface(t, h, near, e[0], w, 0.0, slope);
                self.surface(t, h, join(mid, far), e[0], w, 0.0, peak);
                self.surface(t, h, near, e[1], w, 0.0, mobs);
                self.surface(t, h, join(mid, far), e[1], w, 0.0, slope);
                self.surface(t, h, join(coast, near), join(e[2], e[3]), w, 0.0, middle);
                self.surface(t, h, join(mid, far), e[2], w, 0.0, plateau);
                self.surface(t, h, mid, e[3], w, 0.0, mob);
                self.surface(t, h, far, e[3], w, 0.0, plateau);
                self.surface(t, h, join(coast, far), e[4], w, 0.0, middle);
                self.surface(t, h, join(coast, near), e[5], w, 0.0, sws);
                self.surface(t, h, join(mid, far), e[5], w, 0.0, shattered);
                self.surface(t, h, join(coast, far), e[6], w, 0.0, middle);
            }
        }
    }

    fn mid_slice(&mut self, w: Span) {
        let (coast, near, mid, far, e) = (self.coast, self.near, self.mid, self.far, self.eros);
        let (t12, t34, full) = (join(self.temps[1], self.temps[2]), join(self.temps[3], self.temps[4]), self.full);
        self.surface(full, full, coast, join(e[0], e[2]), w, 0.0, "stony_shore");
        self.surface(t12, full, join(near, far), e[6], w, 0.0, "swamp");
        self.surface(t34, full, join(near, far), e[6], w, 0.0, "mangrove_swamp");
        for i in 0..5 {
            for j in 0..5 {
                let (t, h) = (self.temps[i], self.hums[j]);
                let middle = self.middle(i, j, w);
                let mob = self.middle_or_badlands(i, j, w);
                let mobs = self.middle_badlands_or_slope(i, j, w);
                let shattered = self.shattered(i, j, w);
                let plateau = self.plateau(i, j, w);
                let beach = self.beach(i);
                let sws = self.windswept_savanna(i, j, w, middle);
                let shattered_coast = self.shattered_coast(i, j, w);
                let slope = self.slope(i, j, w);
                self.surface(t, h, join(near, far), e[0], w, 0.0, slope);
                self.surface(t, h, join(near, mid), e[1], w, 0.0, mobs);
                self.surface(t, h, far, e[1], w, 0.0, if i == 0 { slope } else { plateau });
                self.surface(t, h, near, e[2], w, 0.0, middle);
                self.surface(t, h, mid, e[2], w, 0.0, mob);
                self.surface(t, h, far, e[2], w, 0.0, plateau);
                self.surface(t, h, join(coast, near), e[3], w, 0.0, middle);
                self.surface(t, h, join(mid, far), e[3], w, 0.0, mob);
                if w.max < 0 {
                    self.surface(t, h, coast, e[4], w, 0.0, beach);
                    self.surface(t, h, join(near, far), e[4], w, 0.0, middle);
                } else {
                    self.surface(t, h, join(coast, far), e[4], w, 0.0, middle);
                }
                self.surface(t, h, coast, e[5], w, 0.0, shattered_coast);
                self.surface(t, h, near, e[5], w, 0.0, sws);
                self.surface(t, h, join(mid, far), e[5], w, 0.0, shattered);
                if w.max < 0 {
                    self.surface(t, h, coast, e[6], w, 0.0, beach);
                } else {
                    self.surface(t, h, coast, e[6], w, 0.0, middle);
                }
                if i == 0 {
                    self.surface(t, h, join(near, far), e[6], w, 0.0, middle);
                }
            }
        }
    }

    fn low(&mut self, w: Span) {
        let (coast, near, mid, far, e) = (self.coast, self.near, self.mid, self.far, self.eros);
        let (t12, t34, full) = (join(self.temps[1], self.temps[2]), join(self.temps[3], self.temps[4]), self.full);
        self.surface(full, full, coast, join(e[0], e[2]), w, 0.0, "stony_shore");
        self.surface(t12, full, join(near, far), e[6], w, 0.0, "swamp");
        self.surface(t34, full, join(near, far), e[6], w, 0.0, "mangrove_swamp");
        for i in 0..5 {
            for j in 0..5 {
                let (t, h) = (self.temps[i], self.hums[j]);
                let middle = self.middle(i, j, w);
                let mob = self.middle_or_badlands(i, j, w);
                let mobs = self.middle_badlands_or_slope(i, j, w);
                let beach = self.beach(i);
                let sws = self.windswept_savanna(i, j, w, middle);
                let shattered_coast = self.shattered_coast(i, j, w);
                self.surface(t, h, near, join(e[0], e[1]), w, 0.0, mob);
                self.surface(t, h, join(mid, far), join(e[0], e[1]), w, 0.0, mobs);
                self.surface(t, h, near, join(e[2], e[3]), w, 0.0, middle);
                self.surface(t, h, join(mid, far), join(e[2], e[3]), w, 0.0, mob);
                self.surface(t, h, coast, join(e[3], e[4]), w, 0.0, beach);
                self.surface(t, h, join(near, far), e[4], w, 0.0, middle);
                self.surface(t, h, coast, e[5], w, 0.0, shattered_coast);
                self.surface(t, h, near, e[5], w, 0.0, sws);
                self.surface(t, h, join(mid, far), e[5], w, 0.0, middle);
                self.surface(t, h, coast, e[6], w, 0.0, beach);
                if i == 0 {
                    self.surface(t, h, join(near, far), e[6], w, 0.0, middle);
                }
            }
        }
    }

    fn valleys(&mut self, w: Span) {
        let (coast, near, mid, far, inland, e, full) = (self.coast, self.near, self.mid, self.far, self.inland, self.eros, self.full);
        let (frozen, unfrozen) = (self.frozen, self.unfrozen);
        let shore = |b: &'static str| if w.max < 0 { "stony_shore" } else { b };
        self.surface(frozen, full, coast, join(e[0], e[1]), w, 0.0, shore("frozen_river"));
        self.surface(unfrozen, full, coast, join(e[0], e[1]), w, 0.0, shore("river"));
        self.surface(frozen, full, near, join(e[0], e[1]), w, 0.0, "frozen_river");
        self.surface(unfrozen, full, near, join(e[0], e[1]), w, 0.0, "river");
        self.surface(frozen, full, join(coast, far), join(e[2], e[5]), w, 0.0, "frozen_river");
        self.surface(unfrozen, full, join(coast, far), join(e[2], e[5]), w, 0.0, "river");
        self.surface(frozen, full, coast, e[6], w, 0.0, "frozen_river");
        self.surface(unfrozen, full, coast, e[6], w, 0.0, "river");
        self.surface(join(self.temps[1], self.temps[2]), full, join(inland, far), e[6], w, 0.0, "swamp");
        self.surface(join(self.temps[3], self.temps[4]), full, join(inland, far), e[6], w, 0.0, "mangrove_swamp");
        self.surface(frozen, full, join(inland, far), e[6], w, 0.0, "frozen_river");
        for i in 0..5 {
            for j in 0..5 {
                let (t, h) = (self.temps[i], self.hums[j]);
                let mob = self.middle_or_badlands(i, j, w);
                self.surface(t, h, join(mid, far), join(e[0], e[1]), w, 0.0, mob);
            }
        }
    }

    fn inland(&mut self) {
        self.mid_slice(span(-1.0, -0.933_333_34));
        self.high(span(-0.933_333_34, -0.766_666_7));
        self.peaks(span(-0.766_666_7, -0.566_666_66));
        self.high(span(-0.566_666_66, -0.4));
        self.mid_slice(span(-0.4, -0.266_666_68));
        self.low(span(-0.266_666_68, -0.05));
        self.valleys(span(-0.05, 0.05));
        self.low(span(0.05, 0.266_666_68));
        self.mid_slice(span(0.266_666_68, 0.4));
        self.high(span(0.4, 0.566_666_66));
        self.peaks(span(0.566_666_66, 0.766_666_7));
        self.high(span(0.766_666_7, 0.933_333_34));
        self.mid_slice(span(0.933_333_34, 1.0));
    }

    fn caves(&mut self) {
        let full = self.full;
        self.underground(full, full, span(0.8, 1.0), full, full, "dripstone_caves");
        self.underground(full, span(0.7, 1.0), full, full, full, "lush_caves");
        let e01 = join(self.eros[0], self.eros[1]);
        self.bottom(full, full, full, e01, full, "deep_dark");
    }
}

/// The overworld's biome table.
pub fn overworld() -> Vec<Entry> {
    let mut b = Builder::new();
    b.off_coast();
    b.inland();
    b.caves();
    b.out
}

/// The biome nearest a climate.
/// The Nether's five biomes, each at one point of temperature and
/// humidity (the rest at zero), some nudged further away by an offset.
pub fn nether() -> Vec<Entry> {
    let at = |t: f32, h: f32, offset: f32, biome: &'static str| Entry {
        params: [point(t), point(h), point(0.0), point(0.0), point(0.0), point(0.0)],
        offset: q(offset),
        biome,
    };
    vec![
        at(0.0, 0.0, 0.0, "nether_wastes"),
        at(0.0, -0.5, 0.0, "soul_sand_valley"),
        at(0.4, 0.0, 0.0, "crimson_forest"),
        at(0.0, 0.5, 0.375, "warped_forest"),
        at(-0.5, 0.0, 0.175, "basalt_deltas"),
    ]
}

/// The End's biomes (picked from the islands, not from these numbers).
pub fn end() -> Vec<Entry> {
    ["the_end", "end_highlands", "end_midlands", "small_end_islands", "end_barrens"]
        .iter()
        .map(|b| Entry { params: [point(0.0); 6], offset: 0, biome: b })
        .collect()
}

pub fn pick(entries: &[Entry], t: &Target) -> &'static str {
    let v = [t.temperature, t.humidity, t.continentalness, t.erosion, t.depth, t.weirdness];
    let mut best = ("plains", i64::MAX);
    for e in entries {
        let mut d = e.offset * e.offset;
        for k in 0..6 {
            let x = e.params[k].distance(v[k]);
            d += x * x;
            if d >= best.1 {
                break;
            }
        }
        if d < best.1 {
            best = (e.biome, d);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn biomes_where_expected() {
        let table = overworld();
        assert!(table.len() > 1000);
        // Far out to sea: deep ocean (temperate).
        assert_eq!(pick(&table, &Target::new(0.0, 0.0, -0.8, 0.0, 0.0, 0.1)), "deep_ocean");
        // Hot, dry, inland, flat: desert.
        assert_eq!(pick(&table, &Target::new(0.8, -0.8, 0.2, 0.3, 0.0, 0.2)), "desert");
        // Mild and wet-ish inland: forest.
        assert_eq!(pick(&table, &Target::new(0.0, 0.0, 0.2, 0.3, 0.0, -0.2)), "forest");
        // A valley inland: river.
        assert_eq!(pick(&table, &Target::new(0.0, 0.0, 0.2, 0.3, 0.0, 0.0)), "river");
        // Cold, high, far inland, low erosion: a peak.
        assert!(pick(&table, &Target::new(-0.6, 0.0, 0.6, -0.9, 0.0, 0.65)).contains("peaks"));
        // Deep underground, humid: lush caves.
        assert_eq!(pick(&table, &Target::new(0.0, 0.8, 0.2, 0.3, 0.5, 0.2)), "lush_caves");
    }
}
