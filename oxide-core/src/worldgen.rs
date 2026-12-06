//! Reads the game's own world settings from the player's copy of the game
//! (`data/minecraft/worldgen/…`: noise settings, density functions,
//! noises, biomes, placed and configured features, block tags) and builds
//! a `world::gen::chunk::Generator` from them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use crate::assets::Zip;

use crate::world::block::state_of;
use crate::world::blocks::BLOCKS;
use crate::world::gen::chunk::{BiomeInfo, Generator};
use crate::world::gen::climate;
use crate::world::gen::density::{new_id, Df, Spline, SplineValue, D};
use crate::world::gen::features::{Feature, Foliage, HeightP, Heightmap, IntP, OreTarget, Placed, Placement, Pred, StateP, Trunk};
use crate::world::gen::noise::{BlendedNoise, NormalNoise};
use crate::world::gen::rand::{Positional, Xoroshiro};
use crate::world::gen::surface::{Anchor, Cond, Rule};

fn short(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

fn num(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(|x| x.as_f64()).unwrap_or(default)
}

fn int(v: Option<&Value>, default: i32) -> i32 {
    v.and_then(|x| x.as_f64()).map(|x| x as i32).unwrap_or(default)
}

struct Loader<'z> {
    zip: &'z Zip<'z>,
    world: Positional,
    dfs: HashMap<String, D>,
    noises: HashMap<String, Arc<NormalNoise>>,
    placed: HashMap<String, Arc<Placed>>,
    tags: HashMap<String, Vec<usize>>,
    blended: Option<Arc<BlendedNoise>>,
}

impl<'z> Loader<'z> {
    fn json(&self, path: &str) -> Option<Value> {
        self.zip.read(path).and_then(|d| serde_json::from_slice(&d).ok())
    }

    fn noise(&mut self, id: &str) -> Arc<NormalNoise> {
        let key = format!("minecraft:{}", short(id));
        if let Some(n) = self.noises.get(&key) {
            return n.clone();
        }
        let params = self.json(&format!("data/minecraft/worldgen/noise/{}.json", short(id)));
        let first = int(params.as_ref().and_then(|p| p.get("firstOctave")), -7);
        let amps: Vec<f64> = params
            .as_ref()
            .and_then(|p| p.get("amplitudes"))
            .and_then(|a| a.as_array())
            .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
            .unwrap_or_else(|| vec![1.0]);
        let n = Arc::new(NormalNoise::named(&self.world, &key, first, &amps));
        self.noises.insert(key, n.clone());
        n
    }

    fn noise_of(&mut self, v: Option<&Value>) -> Arc<NormalNoise> {
        match v {
            Some(Value::String(s)) => self.noise(s),
            Some(o) => {
                // An inline noise: give it its own name.
                let first = int(o.get("firstOctave"), -7);
                let amps: Vec<f64> = o.get("amplitudes").and_then(|a| a.as_array()).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_else(|| vec![1.0]);
                Arc::new(NormalNoise::named(&self.world, "minecraft:inline", first, &amps))
            }
            None => self.noise("minecraft:offset"),
        }
    }

    fn df(&mut self, v: &Value) -> D {
        match v {
            Value::Number(n) => Df::constant(n.as_f64().unwrap_or(0.0)),
            Value::String(id) => {
                let key = format!("minecraft:{}", short(id));
                if let Some(d) = self.dfs.get(&key) {
                    return d.clone();
                }
                let d = match self.json(&format!("data/minecraft/worldgen/density_function/{}.json", short(id))) {
                    Some(j) => self.df(&j),
                    None => Df::constant(0.0),
                };
                self.dfs.insert(key, d.clone());
                d
            }
            Value::Object(o) => {
                let kind = short(o.get("type").and_then(|t| t.as_str()).unwrap_or(""));
                let arg = |me: &mut Self, k: &str| match o.get(k) {
                    Some(x) => me.df(x),
                    None => Df::constant(0.0),
                };
                Arc::new(match kind {
                    "constant" => Df::Const(num(o.get("argument"), 0.0)),
                    "add" => Df::Add(arg(self, "argument1"), arg(self, "argument2")),
                    "mul" => Df::Mul(arg(self, "argument1"), arg(self, "argument2")),
                    "min" => Df::Min(arg(self, "argument1"), arg(self, "argument2")),
                    "max" => Df::Max(arg(self, "argument1"), arg(self, "argument2")),
                    "abs" => Df::Abs(arg(self, "argument")),
                    "square" => Df::Square(arg(self, "argument")),
                    "cube" => Df::Cube(arg(self, "argument")),
                    "half_negative" => Df::HalfNegative(arg(self, "argument")),
                    "quarter_negative" => Df::QuarterNegative(arg(self, "argument")),
                    "squeeze" => Df::Squeeze(arg(self, "argument")),
                    "invert" => Df::Invert(arg(self, "argument")),
                    "clamp" => Df::Clamp(arg(self, "input"), num(o.get("min"), -1.0), num(o.get("max"), 1.0)),
                    "y_clamped_gradient" => Df::YGradient {
                        from_y: int(o.get("from_y"), -64),
                        to_y: int(o.get("to_y"), 320),
                        from_value: num(o.get("from_value"), 1.0),
                        to_value: num(o.get("to_value"), -1.0),
                    },
                    "noise" => {
                        let noise = self.noise_of(o.get("noise"));
                        Df::Noise { noise, xz: num(o.get("xz_scale"), 1.0), y: num(o.get("y_scale"), 1.0) }
                    }
                    "shifted_noise" => {
                        let noise = self.noise_of(o.get("noise"));
                        Df::ShiftedNoise {
                            sx: arg(self, "shift_x"),
                            sy: arg(self, "shift_y"),
                            sz: arg(self, "shift_z"),
                            xz: num(o.get("xz_scale"), 1.0),
                            y: num(o.get("y_scale"), 1.0),
                            noise,
                        }
                    }
                    "shift_a" => Df::ShiftA(self.noise_of(o.get("argument"))),
                    "shift_b" => Df::ShiftB(self.noise_of(o.get("argument"))),
                    "shift" => Df::Shift(self.noise_of(o.get("argument"))),
                    "range_choice" => Df::RangeChoice {
                        input: arg(self, "input"),
                        min: num(o.get("min_inclusive"), 0.0),
                        max: num(o.get("max_exclusive"), 0.0),
                        inside: arg(self, "when_in_range"),
                        outside: arg(self, "when_out_of_range"),
                    },
                    "spline" => match o.get("spline") {
                        Some(s) => match self.spline(s) {
                            SplineValue::Spline(sp) => Df::Spline(sp),
                            SplineValue::Const(c) => Df::Const(c as f64),
                        },
                        None => Df::Const(0.0),
                    },
                    "weird_scaled_sampler" => Df::WeirdScaled {
                        input: arg(self, "input"),
                        noise: self.noise_of(o.get("noise")),
                        kind: if o.get("rarity_value_mapper").and_then(|r| r.as_str()) == Some("type_1") { 1 } else { 2 },
                    },
                    "interpolated" => Df::Interpolated(arg(self, "argument"), new_id()),
                    "flat_cache" => Df::FlatCache(arg(self, "argument"), new_id()),
                    "cache_2d" => Df::Cache2d(arg(self, "argument"), new_id()),
                    "cache_once" | "cache_all_in_cell" => Df::Pass(arg(self, "argument")),
                    "blend_alpha" => Df::Const(1.0),
                    "blend_offset" | "beardifier" => Df::Const(0.0),
                    "blend_density" => Df::BlendDensity(arg(self, "argument")),
                    "old_blended_noise" => {
                        let b = self.blended.get_or_insert_with(|| {
                            Arc::new(BlendedNoise::new(
                                &self.world,
                                num(o.get("xz_scale"), 0.25),
                                num(o.get("y_scale"), 0.125),
                                num(o.get("xz_factor"), 80.0),
                                num(o.get("y_factor"), 160.0),
                                num(o.get("smear_scale_multiplier"), 8.0),
                            ))
                        });
                        Df::Blended(b.clone())
                    }
                    "end_islands" => Df::EndIslands,
                    _ => Df::Const(0.0),
                })
            }
            _ => Df::constant(0.0),
        }
    }

    fn spline(&mut self, v: &Value) -> SplineValue {
        match v {
            Value::Number(n) => SplineValue::Const(n.as_f64().unwrap_or(0.0) as f32),
            o => {
                let coordinate = match o.get("coordinate") {
                    Some(c) => self.df(c),
                    None => Df::constant(0.0),
                };
                let mut locations = Vec::new();
                let mut values = Vec::new();
                let mut derivatives = Vec::new();
                for p in o.get("points").and_then(|p| p.as_array()).cloned().unwrap_or_default() {
                    locations.push(num(p.get("location"), 0.0) as f32);
                    values.push(match p.get("value") {
                        Some(val) => self.spline(val),
                        None => SplineValue::Const(0.0),
                    });
                    derivatives.push(num(p.get("derivative"), 0.0) as f32);
                }
                SplineValue::Spline(Arc::new(Spline { coordinate, locations, values, derivatives }))
            }
        }
    }

    // ------------------------------------------------------- blocks, tags

    fn state(&self, v: Option<&Value>) -> u16 {
        let Some(v) = v else { return 0 };
        let name = short(v.get("Name").and_then(|n| n.as_str()).unwrap_or("air"));
        let props: Vec<(String, String)> = v
            .get("Properties")
            .and_then(|p| p.as_object())
            .map(|m| m.iter().map(|(k, x)| (k.clone(), x.as_str().map(String::from).unwrap_or_else(|| x.to_string()))).collect())
            .unwrap_or_default();
        let refs: Vec<(&str, &str)> = props.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        state_of(name, &refs).or_else(|| state_of(name, &[])).unwrap_or(0)
    }

    fn tag(&mut self, name: &str, depth: u32) -> Vec<usize> {
        let key = short(name.trim_start_matches('#')).to_string();
        if let Some(t) = self.tags.get(&key) {
            return t.clone();
        }
        let mut out = Vec::new();
        if depth < 6 {
            if let Some(v) = self.json(&format!("data/minecraft/tags/block/{key}.json")) {
                for e in v.get("values").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    let id = match &e {
                        Value::String(s) => s.clone(),
                        o => o.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    };
                    if id.starts_with('#') {
                        out.extend(self.tag(&id, depth + 1));
                    } else if let Some(i) = BLOCKS.iter().position(|b| b.name == short(&id)) {
                        out.push(i);
                    }
                }
            }
        }
        self.tags.insert(key, out.clone());
        out
    }

    fn blocks(&mut self, v: Option<&Value>) -> Vec<usize> {
        let mut out = Vec::new();
        let mut one = |me: &mut Self, s: &str| {
            if s.starts_with('#') {
                out.extend(me.tag(s, 0));
            } else if let Some(i) = BLOCKS.iter().position(|b| b.name == short(s)) {
                out.push(i);
            }
        };
        match v {
            Some(Value::String(s)) => one(self, s),
            Some(Value::Array(a)) => {
                for x in a {
                    if let Some(s) = x.as_str() {
                        one(self, s);
                    }
                }
            }
            _ => {}
        }
        out
    }

    fn provider(&self, v: Option<&Value>) -> StateP {
        let Some(v) = v else { return StateP::Simple(0) };
        match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "simple_state_provider" | "rotated_block_provider" => StateP::Simple(self.state(v.get("state"))),
            "weighted_state_provider" => StateP::Weighted(
                v.get("entries")
                    .and_then(|e| e.as_array())
                    .map(|a| a.iter().map(|e| (self.state(e.get("data")), int(e.get("weight"), 1))).collect())
                    .unwrap_or_default(),
            ),
            "rule_based_state_provider" => self.provider(v.get("fallback")),
            "randomized_int_state_provider" => self.provider(v.get("source")),
            _ => {
                // Noise-based providers: take their first state.
                let first = v.get("states").and_then(|s| s.as_array()).and_then(|a| a.first()).or_else(|| v.get("default_state"));
                StateP::Simple(self.state(first))
            }
        }
    }

    // --------------------------------------------------------- providers

    fn int_p(&self, v: Option<&Value>, default: i32) -> IntP {
        let Some(v) = v else { return IntP::Const(default) };
        if let Some(n) = v.as_f64() {
            return IntP::Const(n as i32);
        }
        let o = v.get("value").filter(|x| x.is_object()).unwrap_or(v);
        match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "constant" => IntP::Const(int(v.get("value"), default)),
            "uniform" | "clamped_normal" | "trapezoid" => IntP::Uniform(int(o.get("min_inclusive"), 0), int(o.get("max_inclusive"), default)),
            "biased_to_bottom" => IntP::BiasedToBottom(int(o.get("min_inclusive"), 0), int(o.get("max_inclusive"), default)),
            "clamped" => IntP::Clamped(Box::new(self.int_p(o.get("source"), default)), int(o.get("min_inclusive"), i32::MIN), int(o.get("max_inclusive"), i32::MAX)),
            "weighted_list" => IntP::Weighted(
                v.get("distribution")
                    .and_then(|d| d.as_array())
                    .map(|a| a.iter().map(|e| (self.int_p(e.get("data"), 0), int(e.get("weight"), 1))).collect())
                    .unwrap_or_default(),
            ),
            _ => IntP::Const(default),
        }
    }

    fn anchor(v: Option<&Value>) -> Anchor {
        match v {
            Some(o) if o.get("absolute").is_some() => Anchor::Absolute(int(o.get("absolute"), 0)),
            Some(o) if o.get("above_bottom").is_some() => Anchor::AboveBottom(int(o.get("above_bottom"), 0)),
            Some(o) if o.get("below_top").is_some() => Anchor::BelowTop(int(o.get("below_top"), 0)),
            _ => Anchor::Absolute(0),
        }
    }

    fn height_p(v: Option<&Value>) -> HeightP {
        let Some(v) = v else { return HeightP::Const(Anchor::Absolute(0)) };
        match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "uniform" => HeightP::Uniform(Self::anchor(v.get("min_inclusive")), Self::anchor(v.get("max_inclusive"))),
            "trapezoid" => HeightP::Trapezoid(Self::anchor(v.get("min_inclusive")), Self::anchor(v.get("max_inclusive")), int(v.get("plateau"), 0)),
            "biased_to_bottom" | "very_biased_to_bottom" => HeightP::BiasedToBottom(Self::anchor(v.get("min_inclusive")), Self::anchor(v.get("max_inclusive"))),
            "constant" => HeightP::Const(Self::anchor(v.get("value"))),
            _ => HeightP::Const(Self::anchor(Some(v))),
        }
    }

    fn heightmap(v: Option<&Value>) -> Heightmap {
        match v.and_then(|x| x.as_str()).unwrap_or("") {
            "OCEAN_FLOOR" | "OCEAN_FLOOR_WG" => Heightmap::OceanFloor,
            "MOTION_BLOCKING" | "MOTION_BLOCKING_NO_LEAVES" => Heightmap::MotionBlocking,
            _ => Heightmap::WorldSurface,
        }
    }

    fn offset(v: Option<&Value>) -> [i32; 3] {
        let a = v.and_then(|x| x.as_array());
        let g = |i: usize| a.and_then(|a| a.get(i)).and_then(|x| x.as_f64()).unwrap_or(0.0) as i32;
        [g(0), g(1), g(2)]
    }

    fn pred(&mut self, v: Option<&Value>) -> Pred {
        let Some(v) = v else { return Pred::True };
        let off = Self::offset(v.get("offset"));
        match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "matching_blocks" => {
                let list = self.blocks(v.get("blocks"));
                if list.iter().all(|i| BLOCKS[*i].name == "air") {
                    Pred::Air(off)
                } else {
                    Pred::Blocks(off, list)
                }
            }
            "matching_block_tag" => {
                let tag = v.get("tag").and_then(|t| t.as_str()).unwrap_or("").to_string();
                Pred::Blocks(off, self.tag(&tag, 0))
            }
            "matching_fluids" => Pred::Water(off),
            "solid" | "has_sturdy_face" => Pred::Solid(off),
            "replaceable" => Pred::Replaceable(off),
            "would_survive" => Pred::Survives(self.state(v.get("state"))),
            "all_of" => Pred::AllOf(v.get("predicates").and_then(|p| p.as_array()).cloned().unwrap_or_default().iter().map(|p| self.pred(Some(p))).collect()),
            "any_of" => Pred::AnyOf(v.get("predicates").and_then(|p| p.as_array()).cloned().unwrap_or_default().iter().map(|p| self.pred(Some(p))).collect()),
            "not" => Pred::Not(Box::new(self.pred(v.get("predicate")))),
            _ => Pred::True,
        }
    }

    // ------------------------------------------------------------ features

    fn placed(&mut self, v: &Value) -> Arc<Placed> {
        match v {
            Value::String(id) => {
                let key = format!("minecraft:{}", short(id));
                if let Some(p) = self.placed.get(&key) {
                    return p.clone();
                }
                // Mark it first, in case it refers to itself.
                self.placed.insert(key.clone(), Arc::new(Placed { id: key.clone(), feature: Arc::new(Feature::Nothing), placement: vec![] }));
                let p = match self.json(&format!("data/minecraft/worldgen/placed_feature/{}.json", short(id))) {
                    Some(j) => {
                        let inner = self.placed(&j);
                        Arc::new(Placed { id: key.clone(), feature: inner.feature.clone(), placement: inner.placement.clone() })
                    }
                    None => Arc::new(Placed { id: key.clone(), feature: Arc::new(Feature::Nothing), placement: vec![] }),
                };
                self.placed.insert(key, p.clone());
                p
            }
            o => {
                let feature = match o.get("feature") {
                    Some(f) => self.configured(f),
                    None => Arc::new(Feature::Nothing),
                };
                let placement = o
                    .get("placement")
                    .and_then(|p| p.as_array())
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|m| self.placement(m))
                    .collect();
                Arc::new(Placed { id: String::new(), feature, placement })
            }
        }
    }

    fn placement(&mut self, m: &Value) -> Placement {
        match short(m.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "count" => Placement::Count(self.int_p(m.get("count"), 1)),
            "count_on_every_layer" => Placement::Layers(self.int_p(m.get("count"), 1)),
            "rarity_filter" => Placement::Rarity(int(m.get("chance"), 1).max(1) as u32),
            "in_square" => Placement::InSquare,
            "biome" => Placement::Biome,
            "height_range" => Placement::Height(Self::height_p(m.get("height"))),
            "heightmap" => Placement::Heightmap(Self::heightmap(m.get("heightmap"))),
            "surface_water_depth_filter" => Placement::WaterDepth(int(m.get("max_water_depth"), 0)),
            "noise_based_count" => Placement::NoiseCount {
                ratio: int(m.get("noise_to_count_ratio"), 1),
                factor: num(m.get("noise_factor"), 1.0).max(0.0001),
                offset: num(m.get("noise_offset"), 0.0),
            },
            "noise_threshold_count" => Placement::NoiseThreshold {
                level: num(m.get("noise_level"), 0.0),
                below: int(m.get("below_noise"), 0),
                above: int(m.get("above_noise"), 0),
            },
            "random_offset" => Placement::Offset { xz: self.int_p(m.get("xz_spread"), 0), y: self.int_p(m.get("y_spread"), 0) },
            "surface_relative_threshold_filter" => Placement::SurfaceRelative {
                map: Self::heightmap(m.get("heightmap")),
                min: int(m.get("min_inclusive"), i32::MIN),
                max: int(m.get("max_inclusive"), i32::MAX),
            },
            "block_predicate_filter" => Placement::Filter(self.pred(m.get("predicate"))),
            "environment_scan" => Placement::Scan {
                up: m.get("direction_of_search").and_then(|d| d.as_str()) == Some("up"),
                max: int(m.get("max_steps"), 12),
            },
            _ => Placement::Never,
        }
    }

    fn configured(&mut self, v: &Value) -> Arc<Feature> {
        if let Value::String(id) = v {
            return match self.json(&format!("data/minecraft/worldgen/configured_feature/{}.json", short(id))) {
                Some(j) => self.configured(&j),
                None => Arc::new(Feature::Nothing),
            };
        }
        let c = v.get("config").cloned().unwrap_or(Value::Null);
        let c = &c;
        Arc::new(match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "ore" | "scattered_ore" => {
                let mut targets = Vec::new();
                for t in c.get("targets").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    let state = self.state(t.get("state"));
                    let rule = t.get("target").cloned().unwrap_or(Value::Null);
                    let target = match short(rule.get("predicate_type").and_then(|p| p.as_str()).unwrap_or("")) {
                        "tag_match" => OreTarget::Blocks(self.tag(rule.get("tag").and_then(|x| x.as_str()).unwrap_or(""), 0)),
                        "block_match" | "random_block_match" => {
                            OreTarget::Blocks(self.blocks(rule.get("block")))
                        }
                        "blockstate_match" | "random_blockstate_match" => OreTarget::State(self.state(rule.get("block_state"))),
                        _ => continue,
                    };
                    targets.push((target, state));
                }
                Feature::Ore { size: int(c.get("size"), 8), discard: num(c.get("discard_chance_on_air_exposure"), 0.0) as f32, targets }
            }
            "tree" => {
                let tp = c.get("trunk_placer").cloned().unwrap_or(Value::Null);
                let fp = c.get("foliage_placer").cloned().unwrap_or(Value::Null);
                let trunk = match short(tp.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
                    "giant_trunk_placer" | "mega_jungle_trunk_placer" | "dark_oak_trunk_placer" => Trunk::Giant,
                    "fancy_trunk_placer" => Trunk::Fancy,
                    "forking_trunk_placer" | "cherry_trunk_placer" | "bending_trunk_placer" | "upwards_branching_trunk_placer" => Trunk::Forking,
                    _ => Trunk::Straight,
                };
                let foliage = match short(fp.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
                    "spruce_foliage_placer" | "pine_foliage_placer" | "mega_pine_foliage_placer" => Foliage::Cone,
                    "acacia_foliage_placer" => Foliage::Flat,
                    "dark_oak_foliage_placer" | "random_spread_foliage_placer" | "cherry_foliage_placer" => Foliage::Wide,
                    "fancy_foliage_placer" => Foliage::Sphere,
                    "bush_foliage_placer" => Foliage::Bush,
                    _ => Foliage::Blob,
                };
                let radius = match self.int_p(fp.get("radius"), 2) {
                    IntP::Const(v) => v,
                    IntP::Uniform(a, _) => a,
                    _ => 2,
                };
                let fh = int(fp.get("height").or_else(|| fp.get("trunk_height")).or_else(|| fp.get("crown_height")), 3);
                Feature::Tree {
                    trunk_state: self.provider(c.get("trunk_provider")),
                    leaves: self.provider(c.get("foliage_provider")),
                    trunk,
                    base: int(tp.get("base_height"), 4),
                    rand_a: int(tp.get("height_rand_a"), 2),
                    rand_b: int(tp.get("height_rand_b"), 0),
                    foliage,
                    radius,
                    foliage_height: fh,
                }
            }
            "random_patch" | "flower" | "no_bonemeal_flower" => Feature::Patch {
                tries: int(c.get("tries"), 64),
                xz: int(c.get("xz_spread"), 7),
                y: int(c.get("y_spread"), 3),
                inner: match c.get("feature") {
                    Some(f) => self.placed(f),
                    None => Arc::new(Placed { id: String::new(), feature: Arc::new(Feature::Nothing), placement: vec![] }),
                },
            },
            "simple_block" => Feature::Block(self.provider(c.get("to_place"))),
            "random_selector" => {
                let options = c
                    .get("features")
                    .and_then(|f| f.as_array())
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|e| (e.get("feature").map(|f| self.placed(f)).unwrap_or_else(|| Arc::new(Placed { id: String::new(), feature: Arc::new(Feature::Nothing), placement: vec![] })), num(e.get("chance"), 0.0) as f32))
                    .collect();
                let default = match c.get("default") {
                    Some(d) => self.placed(d),
                    None => Arc::new(Placed { id: String::new(), feature: Arc::new(Feature::Nothing), placement: vec![] }),
                };
                Feature::Selector { options, default }
            }
            "simple_random_selector" => {
                let list = match c.get("features") {
                    Some(Value::Array(a)) => a.iter().map(|f| self.placed(f)).collect(),
                    Some(f) => vec![self.placed(f)],
                    None => vec![],
                };
                Feature::Simple(list)
            }
            "disk" => {
                let targets = match c.get("target") {
                    Some(t) => match self.pred(Some(t)) {
                        Pred::Blocks(_, list) => list,
                        _ => self.tag("minecraft:dirt", 0),
                    },
                    None => self.tag("minecraft:dirt", 0),
                };
                Feature::Disk { state: self.provider(c.get("state_provider")), radius: self.int_p(c.get("radius"), 2), half_height: int(c.get("half_height"), 1), targets }
            }
            "block_column" => Feature::Column {
                layers: c
                    .get("layers")
                    .and_then(|l| l.as_array())
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|l| (self.int_p(l.get("height"), 1), self.provider(l.get("provider"))))
                    .collect(),
            },
            "freeze_top_layer" => Feature::FreezeTop,
            "desert_well" => Feature::DesertWell,
            "huge_fungus" => Feature::HugeFungus { stem: self.state(c.get("stem_state")), hat: self.state(c.get("hat_state")), decor: self.state(c.get("decor_state")) },
            "glowstone_blob" => Feature::Glowstone,
            "weeping_vines" => Feature::Vines { body: s_of("weeping_vines_plant"), tip: s_of("weeping_vines"), up: false },
            "twisting_vines" => Feature::Vines { body: s_of("twisting_vines_plant"), tip: s_of("twisting_vines"), up: true },
            "basalt_columns" => Feature::BasaltColumns { reach: self.int_p(c.get("reach"), 1), height: self.int_p(c.get("height"), 1) },
            "basalt_pillar" => Feature::BasaltPillar,
            "nether_forest_vegetation" => Feature::NetherPlants { state: self.provider(c.get("state_provider")), spread: int(c.get("spread_width"), 8) },
            "spring_feature" => Feature::Spring { state: self.state(c.get("state")) },
            "delta_feature" => Feature::Delta { contents: self.state(c.get("contents")), rim: self.state(c.get("rim")), size: self.int_p(c.get("size"), 3) },
            "netherrack_replace_blobs" | "replace_blobs" => Feature::ReplaceBlobs { target: self.state(c.get("target")), state: self.state(c.get("state")), radius: self.int_p(c.get("radius"), 3) },
            "end_spike" => Feature::EndSpikes,
            "end_island" => Feature::EndIsland,
            "chorus_plant" => Feature::Chorus,
            "fossil" => {
                let list = c
                    .get("fossil_structures")
                    .and_then(|f| f.as_array())
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|id| id.as_str())
                    .filter_map(|id| self.zip.read(&format!("data/minecraft/structure/{}.nbt", short(id))))
                    .filter_map(|d| crate::structures::parse_template(&d))
                    .map(Arc::new)
                    .collect();
                Feature::Templates(list)
            }
            _ => Feature::Nothing,
        })
    }

    // ------------------------------------------------------- surface rules

    fn cond(&mut self, v: &Value) -> Cond {
        match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "biome" => Cond::Biome(
                v.get("biome_is").and_then(|b| b.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| short(s).to_string()).collect()).unwrap_or_default(),
            ),
            "noise_threshold" => {
                let noise = self.noise_of(v.get("noise"));
                Cond::Noise { noise, min: num(v.get("min_threshold"), -1.0), max: num(v.get("max_threshold"), 1.0) }
            }
            "vertical_gradient" => {
                let name = v.get("random_name").and_then(|n| n.as_str()).unwrap_or("minecraft:gradient");
                Cond::VerticalGradient {
                    random: self.world.from_hash_of(name).fork_positional(),
                    true_at: Self::anchor(v.get("true_at_and_below")),
                    false_at: Self::anchor(v.get("false_at_and_above")),
                }
            }
            "y_above" => Cond::YAbove {
                anchor: Self::anchor(v.get("anchor")),
                mult: int(v.get("surface_depth_multiplier"), 0),
                add_stone_depth: v.get("add_stone_depth").and_then(|x| x.as_bool()).unwrap_or(false),
            },
            "water" => Cond::Water {
                offset: int(v.get("offset"), 0),
                mult: int(v.get("surface_depth_multiplier"), 0),
                add_stone_depth: v.get("add_stone_depth").and_then(|x| x.as_bool()).unwrap_or(false),
            },
            "temperature" => Cond::Temperature,
            "steep" => Cond::Steep,
            "hole" => Cond::Hole,
            "above_preliminary_surface" => Cond::AbovePreliminarySurface,
            "not" => match v.get("invert") {
                Some(inner) => Cond::Not(Box::new(self.cond(inner))),
                None => Cond::Never,
            },
            "stone_depth" => Cond::StoneDepth {
                offset: int(v.get("offset"), 0),
                add_surface_depth: v.get("add_surface_depth").and_then(|x| x.as_bool()).unwrap_or(false),
                secondary_range: int(v.get("secondary_depth_range"), 0),
                ceiling: v.get("surface_type").and_then(|x| x.as_str()) == Some("ceiling"),
            },
            _ => Cond::Never,
        }
    }

    fn rule(&mut self, v: &Value) -> Rule {
        match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "sequence" => Rule::Sequence(v.get("sequence").and_then(|s| s.as_array()).cloned().unwrap_or_default().iter().map(|r| self.rule(r)).collect()),
            "condition" => {
                let cond = v.get("if_true").map(|c| self.cond(c)).unwrap_or(Cond::Never);
                let then = v.get("then_run").map(|r| self.rule(r)).unwrap_or(Rule::Nothing);
                Rule::If(cond, Box::new(then))
            }
            "block" => Rule::Block(self.state(v.get("result_state"))),
            "bandlands" => Rule::Bandlands,
            _ => Rule::Nothing,
        }
    }
}

/// Builds the overworld generator from the game's files.
pub fn load(zip: &Zip, seed: u64) -> Result<Generator, String> {
    load_dim(zip, seed, crate::world::gen::Dim::Overworld)
}

/// Builds a dimension's generator (overworld, Nether or End).
pub fn load_dim(zip: &Zip, seed: u64, dim: crate::world::gen::Dim) -> Result<Generator, String> {
    use crate::world::gen::Dim;
    let world = Xoroshiro::from_seed(seed).fork_positional();
    let mut l = Loader { zip, world, dfs: HashMap::new(), noises: HashMap::new(), placed: HashMap::new(), tags: HashMap::new(), blended: None };
    let settings = l.json(&format!("data/minecraft/worldgen/noise_settings/{}.json", dim.settings())).ok_or("The game files have no world settings")?;
    let noise = settings.get("noise").cloned().unwrap_or(Value::Null);
    let (min_y, height) = (int(noise.get("min_y"), -64), int(noise.get("height"), 384));
    let router = settings.get("noise_router").cloned().ok_or("The world settings have no noise router")?;
    let mut get = |k: &str| match router.get(k) {
        Some(v) => l.df(v),
        None => Df::constant(0.0),
    };
    let final_density = get("final_density");
    let climate = [get("temperature"), get("vegetation"), get("continents"), get("erosion"), get("depth"), get("ridges")];
    let surface_rule = match settings.get("surface_rule") {
        Some(r) => l.rule(r),
        None => Rule::Nothing,
    };
    let surface_noise = l.noise("minecraft:surface");
    let surface_secondary = l.noise("minecraft:surface_secondary");
    let info_noise = Arc::new(NormalNoise::named(&l.world, "minecraft:biome_info", -7, &[1.0, 1.0]));

    // Biomes and their features.
    let table = match dim {
        Dim::Overworld => climate::overworld(),
        Dim::Nether => climate::nether(),
        Dim::End => climate::end(),
    };
    let names: HashSet<&str> = table.iter().map(|e| e.biome).collect();
    let mut biome_info = HashMap::new();
    let mut carvers: Vec<crate::world::gen::carver::Carver> = Vec::new();
    let mut carver_ids: HashMap<String, Option<usize>> = HashMap::new();
    for name in names {
        let Some(b) = l.json(&format!("data/minecraft/worldgen/biome/{name}.json")) else { continue };
        let mut features = Vec::new();
        let mut ids = HashSet::new();
        for step in b.get("features").and_then(|f| f.as_array()).cloned().unwrap_or_default() {
            let list: Vec<Value> = match step {
                Value::Array(a) => a,
                Value::String(s) => vec![Value::String(s)],
                _ => vec![],
            };
            let mut placed = Vec::new();
            for f in &list {
                if let Some(id) = f.as_str() {
                    ids.insert(format!("minecraft:{}", short(id)));
                }
                placed.push(l.placed(f));
            }
            features.push(placed);
        }
        // Its carvers: a list, or (older files) lists by "air"/"liquid".
        let mut carver_list = Vec::new();
        let ids_here: Vec<String> = match b.get("carvers") {
            Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
            Some(Value::String(t)) => vec![t.clone()],
            Some(Value::Object(o)) => o.values().flat_map(|v| match v {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>(),
                Value::String(t) => vec![t.clone()],
                _ => vec![],
            }).collect(),
            _ => vec![],
        };
        for id in ids_here {
            let id = short(&id).to_string();
            let index = *carver_ids.entry(id.clone()).or_insert_with(|| {
                let c = l.json(&format!("data/minecraft/worldgen/configured_carver/{id}.json")).and_then(|v| carver(&v, min_y, height));
                c.map(|c| {
                    carvers.push(c);
                    carvers.len() - 1
                })
            });
            if let Some(i) = index {
                carver_list.push(i);
            }
        }
        biome_info.insert(name.to_string(), BiomeInfo { temperature: num(b.get("temperature"), 0.8) as f32, features, feature_ids: ids, carvers: carver_list });
    }
    let s = |n: &str| state_of(n, &[]).unwrap_or(1);
    let bands = ["orange_terracotta", "terracotta", "yellow_terracotta", "terracotta", "brown_terracotta", "red_terracotta", "terracotta", "white_terracotta", "light_gray_terracotta", "terracotta", "orange_terracotta", "red_terracotta"]
        .iter()
        .map(|n| s(n))
        .collect();
    let default_block = l.state(settings.get("default_block"));
    let default_fluid = l.state(settings.get("default_fluid"));
    Ok(Generator {
        seed,
        min_y: int(noise.get("min_y"), -64),
        height: int(noise.get("height"), 384),
        sea_level: int(settings.get("sea_level"), 63),
        cell_w: int(noise.get("size_horizontal"), 1) * 4,
        cell_h: int(noise.get("size_vertical"), 2) * 4,
        default_block: if default_block == 0 { s("stone") } else { default_block },
        default_fluid: if default_fluid == 0 { s("water") } else { default_fluid },
        final_density,
        climate,
        surface_rule,
        surface_noise,
        surface_secondary,
        info_noise,
        biomes: table,
        biome_info,
        bands,
        lava: s("lava"),
        water: s("water"),
        ice: s("ice"),
        snow: s("snow"),
        dirt: s("dirt"),
        structures: None,
        dim,
        aquifers: settings.get("aquifers_enabled").and_then(|a| a.as_bool()).unwrap_or(true),
        carvers,
        tunnels: Default::default(),
        start_biomes: Default::default(),
    })
}

/// A float provider as a range (fixed, or uniform between two values).
fn frange(v: Option<&Value>, default: f32) -> crate::world::gen::carver::Range {
    use crate::world::gen::carver::Range;
    match v {
        Some(Value::Number(n)) => {
            let f = n.as_f64().unwrap_or(default as f64) as f32;
            Range(f, f)
        }
        Some(o) => {
            let lo = o.get("min_inclusive").or_else(|| o.get("min")).and_then(|x| x.as_f64()).unwrap_or(default as f64) as f32;
            let hi = o.get("max_inclusive").or_else(|| o.get("max")).or_else(|| o.get("max_exclusive")).and_then(|x| x.as_f64()).unwrap_or(lo as f64) as f32;
            Range(lo, hi)
        }
        None => Range(default, default),
    }
}

/// A configured carver (caves and canyons; nether caves aren't for here).
fn carver(v: &Value, min_y: i32, height: i32) -> Option<crate::world::gen::carver::Carver> {
    use crate::world::gen::carver::{Carver, CarverKind, Range};
    let kind = match short(v.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
        "cave" | "nether_cave" => CarverKind::Cave,
        "canyon" => CarverKind::Canyon,
        _ => return None,
    };
    let c = v.get("config")?;
    let lava_level = Loader::anchor(c.get("lava_level")).resolve(min_y, height);
    let shape = c.get("shape");
    Some(Carver {
        kind,
        probability: c.get("probability").and_then(|p| p.as_f64()).unwrap_or(0.1) as f32,
        y: Loader::height_p(c.get("y")),
        y_scale: frange(c.get("yScale"), 1.0),
        lava_level,
        horizontal: if kind == CarverKind::Canyon {
            frange(shape.and_then(|s| s.get("horizontal_radius_factor")), 1.0)
        } else {
            frange(c.get("horizontal_radius_multiplier"), 1.0)
        },
        vertical: if kind == CarverKind::Canyon { Range(1.0, 1.0) } else { frange(c.get("vertical_radius_multiplier"), 1.0) },
        floor: if kind == CarverKind::Canyon { Range(-0.6, -0.6) } else { frange(c.get("floor_level"), -0.7) },
    })
}

/// Loads the generator from the downloaded game file, if it's there.
pub fn from_game_files(seed: u64) -> Result<Generator, String> {
    from_game_files_dim(seed, crate::world::gen::Dim::Overworld)
}

/// The structures, shared by every dimension of a world (they keep the game
/// file open to read building pieces).
static STRUCTURES: std::sync::Mutex<Option<(u64, Arc<crate::structures::Structures>)>> = std::sync::Mutex::new(None);

pub fn from_game_files_dim(seed: u64, dim: crate::world::gen::Dim) -> Result<Generator, String> {
    let data = crate::assets::read_jar().ok_or("Sign in once so OxideMC can get the game files.")?;
    let archive = crate::assets::Archive::new(data)?;
    let mut g = load_dim(&archive.zip(), seed, dim)?;
    let cached = STRUCTURES.lock().ok().and_then(|s| s.as_ref().filter(|(s0, _)| *s0 == seed).map(|(_, st)| st.clone()));
    let structures = match cached {
        Some(s) => s,
        None => {
            let s = Arc::new(crate::structures::Structures::load(archive, seed));
            if let Ok(mut slot) = STRUCTURES.lock() {
                *slot = Some((seed, s.clone()));
            }
            s
        }
    };
    if structures.set_count() > 0 {
        g.structures = Some(structures);
    }
    Ok(g)
}

/// A block's plain state by name (0 if unknown).
fn s_of(name: &str) -> u16 {
    state_of(name, &[]).unwrap_or(0)
}
