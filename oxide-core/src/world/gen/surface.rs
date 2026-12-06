//! Surface rules: which blocks go on top (grass, sand, snow, terracotta…),
//! from the rules in the game's noise settings. They look at the biome,
//! the depth below the surface, water above, noise and height.

use std::sync::Arc;

use super::noise::NormalNoise;
use super::rand::Positional;

#[derive(Clone, Copy, Debug)]
pub enum Anchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
}

impl Anchor {
    pub fn resolve(&self, min_y: i32, height: i32) -> i32 {
        match *self {
            Anchor::Absolute(v) => v,
            Anchor::AboveBottom(v) => min_y + v,
            Anchor::BelowTop(v) => min_y + height - 1 - v,
        }
    }
}

#[derive(Clone)]
pub enum Cond {
    Biome(Vec<String>),
    Noise { noise: Arc<NormalNoise>, min: f64, max: f64 },
    VerticalGradient { random: Positional, true_at: Anchor, false_at: Anchor },
    YAbove { anchor: Anchor, mult: i32, add_stone_depth: bool },
    Water { offset: i32, mult: i32, add_stone_depth: bool },
    Temperature,
    Steep,
    Not(Box<Cond>),
    Hole,
    AbovePreliminarySurface,
    StoneDepth { offset: i32, add_surface_depth: bool, secondary_range: i32, ceiling: bool },
    /// Something we don't know: never true.
    Never,
}

#[derive(Clone)]
pub enum Rule {
    Sequence(Vec<Rule>),
    If(Cond, Box<Rule>),
    Block(u16),
    Bandlands,
    Nothing,
}

/// What the rules can see about the block being decided.
pub struct Ctx<'a> {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub min_y: i32,
    pub height: i32,
    pub biome: &'a str,
    pub surface_depth: i32,
    pub surface_secondary: f64,
    pub stone_above: i32,
    pub stone_below: i32,
    /// The top of water above (i32::MIN: none).
    pub water_height: i32,
    pub min_surface: i32,
    pub steep: bool,
    pub cold: bool,
    pub bands: &'a [u16],
}

impl Cond {
    pub fn test(&self, c: &Ctx) -> bool {
        match self {
            Cond::Biome(list) => list.iter().any(|b| b == c.biome),
            Cond::Noise { noise, min, max } => {
                let v = noise.value(c.x as f64, 0.0, c.z as f64);
                v >= *min && v <= *max
            }
            Cond::VerticalGradient { random, true_at, false_at } => {
                let lo = true_at.resolve(c.min_y, c.height);
                let hi = false_at.resolve(c.min_y, c.height);
                if c.y <= lo {
                    true
                } else if c.y >= hi {
                    false
                } else {
                    let chance = 1.0 - (c.y - lo) as f64 / (hi - lo) as f64;
                    (random.at(c.x, c.y, c.z).next_float() as f64) < chance
                }
            }
            Cond::YAbove { anchor, mult, add_stone_depth } => {
                c.y + if *add_stone_depth { c.stone_above } else { 0 } >= anchor.resolve(c.min_y, c.height) + c.surface_depth * mult
            }
            Cond::Water { offset, mult, add_stone_depth } => {
                c.water_height == i32::MIN || c.y + if *add_stone_depth { c.stone_above } else { 0 } >= c.water_height + offset + c.surface_depth * mult
            }
            Cond::Temperature => c.cold,
            Cond::Steep => c.steep,
            Cond::Not(inner) => !inner.test(c),
            Cond::Hole => c.surface_depth <= 0,
            Cond::AbovePreliminarySurface => c.y >= c.min_surface,
            Cond::StoneDepth { offset, add_surface_depth, secondary_range, ceiling } => {
                let depth = if *ceiling { c.stone_below } else { c.stone_above };
                let surface = if *add_surface_depth { c.surface_depth } else { 0 };
                let extra = if *secondary_range == 0 {
                    0
                } else {
                    (((c.surface_secondary + 1.0) / 2.0) * *secondary_range as f64) as i32
                };
                depth <= 1 + offset + surface + extra
            }
            Cond::Never => false,
        }
    }
}

impl Rule {
    pub fn apply(&self, c: &Ctx) -> Option<u16> {
        match self {
            Rule::Sequence(list) => list.iter().find_map(|r| r.apply(c)),
            Rule::If(cond, then) => {
                if cond.test(c) {
                    then.apply(c)
                } else {
                    None
                }
            }
            Rule::Block(s) => Some(*s),
            Rule::Bandlands => {
                if c.bands.is_empty() {
                    None
                } else {
                    let i = (c.y + (c.surface_secondary * 4.0) as i32).rem_euclid(c.bands.len() as i32) as usize;
                    Some(c.bands[i])
                }
            }
            Rule::Nothing => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(biome: &'a str, y: i32, stone_above: i32, water: i32) -> Ctx<'a> {
        Ctx {
            x: 0,
            y,
            z: 0,
            min_y: -64,
            height: 384,
            biome,
            surface_depth: 3,
            surface_secondary: 0.0,
            stone_above,
            stone_below: 10,
            water_height: water,
            min_surface: 60,
            steep: false,
            cold: false,
            bands: &[],
        }
    }

    #[test]
    fn grass_on_top_dirt_below_sand_in_deserts() {
        // floor: (desert ? sand : (water ok ? grass : dirt)); under floor: dirt
        let floor = Cond::StoneDepth { offset: 0, add_surface_depth: false, secondary_range: 0, ceiling: false };
        let under = Cond::StoneDepth { offset: 0, add_surface_depth: true, secondary_range: 0, ceiling: false };
        let rule = Rule::Sequence(vec![
            Rule::If(Cond::Biome(vec!["desert".into()]), Box::new(Rule::If(under.clone(), Box::new(Rule::Block(30))))),
            Rule::If(
                floor,
                Box::new(Rule::Sequence(vec![
                    Rule::If(Cond::Water { offset: -1, mult: 0, add_stone_depth: false }, Box::new(Rule::Block(10))),
                    Rule::Block(20),
                ])),
            ),
            Rule::If(under, Box::new(Rule::Block(20))),
        ]);
        assert_eq!(rule.apply(&ctx("plains", 70, 1, i32::MIN)), Some(10));
        assert_eq!(rule.apply(&ctx("plains", 69, 2, i32::MIN)), Some(20));
        assert_eq!(rule.apply(&ctx("plains", 60, 9, i32::MIN)), None);
        assert_eq!(rule.apply(&ctx("desert", 70, 1, i32::MIN)), Some(30));
        // Under deep water: dirt, not grass.
        assert_eq!(rule.apply(&ctx("plains", 50, 1, 63)), Some(20));
    }
}
