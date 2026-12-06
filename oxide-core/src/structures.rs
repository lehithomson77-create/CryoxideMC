//! Structures from the game's files: structure sets (where), structures
//! (what kind, which biomes), template pools (village pieces) and the
//! saved building pieces themselves (`data/minecraft/structure/*.nbt`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::assets::Archive;
use crate::proto::nbt::{self, Tag};
use crate::proto::wire::Reader;
use crate::world::gen::chunk::{Generator, StructureSource};
use crate::world::gen::rand::Xoroshiro;
use crate::world::gen::structure::{
    assemble, frequency_keeps, parse_state_string, spread_chunk, Face, Jigsaw, Library, Piece, Pool, PoolElement, Template,
};

fn short(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Reads a saved building piece (gzipped NBT).
pub fn parse_template(data: &[u8]) -> Option<Template> {
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(data).read_to_end(&mut raw).ok()?;
    let root = nbt::read_file(&mut Reader::new(&raw)).ok()?;
    let size: Vec<i32> = root.get("size")?.as_list().iter().filter_map(|t| t.as_int()).collect();
    if size.len() != 3 {
        return None;
    }
    let palette: &[Tag] = match root.get("palette") {
        Some(p) => p.as_list(),
        None => root.get("palettes").and_then(|p| p.as_list().first()).map(|p| p.as_list()).unwrap_or(&[]),
    };
    let states: Vec<(u16, String, Vec<(String, String)>)> = palette
        .iter()
        .map(|e| {
            let name = short(e.get("Name").and_then(|n| n.as_str()).unwrap_or("air")).to_string();
            let props: Vec<(String, String)> = e
                .get("Properties")
                .map(|p| p.entries().iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
                .unwrap_or_default();
            let refs: Vec<(&str, &str)> = props.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let state = crate::world::block::state_of(&name, &refs).or_else(|| crate::world::block::state_of(&name, &[])).unwrap_or(0);
            (state, name, props)
        })
        .collect();
    let mut t = Template { size: [size[0], size[1], size[2]], ..Default::default() };
    for b in root.get("blocks").map(|b| b.as_list()).unwrap_or(&[]) {
        let pos: Vec<i32> = b.get("pos").map(|p| p.as_list().iter().filter_map(|x| x.as_int()).collect()).unwrap_or_default();
        let Some(idx) = b.get("state").and_then(|s| s.as_int()) else { continue };
        let Some((state, name, props)) = states.get(idx as usize) else { continue };
        if pos.len() != 3 || name == "structure_void" {
            continue;
        }
        let p = [pos[0], pos[1], pos[2]];
        if let Some(table) = b.get("nbt").and_then(|n| n.get("LootTable")).and_then(|l| l.as_str()) {
            t.loot.push((p, short(table).to_string()));
        }
        if name == "jigsaw" {
            let data = b.get("nbt");
            let s = |k: &str| data.and_then(|d| d.get(k)).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let orientation = props.iter().find(|(k, _)| k == "orientation").map(|(_, v)| v.as_str()).unwrap_or("north_up");
            let (front, top) = orientation.split_once('_').unwrap_or(("north", "up"));
            t.jigsaws.push(Jigsaw {
                pos: p,
                front: Face::from_name(front).unwrap_or(Face::North),
                top: Face::from_name(top).unwrap_or(Face::Up),
                name: s("name"),
                target: s("target"),
                pool: s("pool"),
                rollable: s("joint") != "aligned",
                priority: data.and_then(|d| d.get("placement_priority")).and_then(|v| v.as_int()).unwrap_or(0),
            });
            let fin = s("final_state");
            let fin = if fin.is_empty() { "minecraft:air".to_string() } else { fin };
            if !fin.contains("structure_void") {
                t.blocks.push((p, parse_state_string(&fin)));
            }
            continue;
        }
        t.blocks.push((p, *state));
    }
    Some(t)
}

/// Where a jigsaw structure's start piece goes.
#[derive(Clone, Copy, Debug)]
enum StartY {
    /// On the ground, this far up (or down: trail ruins are buried).
    Ground(i32),
    /// At a height between these (ancient cities deep down).
    Absolute(i32, i32),
}

#[derive(Clone, Debug)]
enum Kind {
    Jigsaw { start_pool: String, size: u32, max_dist: i32, start_jigsaw: Option<String>, start: StartY, aliases: Vec<Value> },
    Stronghold,
    Fortress,
    EndCity,
    NetherFossil,
    Monument,
    Mansion,
    BuriedTreasure,
    DesertPyramid,
    JungleTemple,
    SwampHut,
    Mineshaft,
    Igloo,
    Shipwreck { beached: bool },
    OceanRuin { warm: bool },
    RuinedPortal,
    Unsupported,
}

#[derive(Clone, Debug)]
struct Def {
    biomes: HashSet<String>,
    kind: Kind,
}

#[derive(Clone, Debug)]
struct Set {
    /// Strongholds: fixed places in rings round the middle of the world.
    rings: Option<Vec<(i32, i32)>>,
    spacing: i32,
    separation: i32,
    salt: i32,
    triangular: bool,
    frequency: f32,
    structures: Vec<(Def, i32)>,
    reach: i32,
}

pub struct Structures {
    archive: Archive,
    seed: i64,
    sets: Vec<Set>,
    templates: Mutex<HashMap<String, Option<Arc<Template>>>>,
    pools: Mutex<HashMap<String, Option<Arc<Pool>>>>,
    starts: Mutex<HashMap<(u8, usize, i32, i32), Arc<Vec<Piece>>>>,
}

fn json(archive: &Archive, path: &str) -> Option<Value> {
    archive.read(path).and_then(|d| serde_json::from_slice(&d).ok())
}

fn biome_tag(archive: &Archive, name: &str, depth: u32, out: &mut HashSet<String>) {
    if depth > 6 {
        return;
    }
    let Some(v) = json(archive, &format!("data/minecraft/tags/worldgen/biome/{}.json", short(name.trim_start_matches('#')))) else { return };
    for e in v.get("values").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        let id = match &e {
            Value::String(s) => s.clone(),
            o => o.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        };
        if id.starts_with('#') {
            biome_tag(archive, &id, depth + 1, out);
        } else {
            out.insert(short(&id).to_string());
        }
    }
}

impl Structures {
    pub fn load(archive: Archive, seed: u64) -> Structures {
        let mut sets = Vec::new();
        for path in archive.names_under("data/minecraft/worldgen/structure_set/") {
            let Some(v) = json(&archive, &path) else { continue };
            let p = v.get("placement").cloned().unwrap_or(Value::Null);
            let placement = short(p.get("type").and_then(|t| t.as_str()).unwrap_or("")).to_string();
            if placement != "random_spread" && placement != "concentric_rings" {
                continue;
            }
            let mut structures = Vec::new();
            let mut reach = 3;
            for e in v.get("structures").and_then(|s| s.as_array()).cloned().unwrap_or_default() {
                let id = e.get("structure").and_then(|s| s.as_str()).unwrap_or("").to_string();
                let Some(def) = json(&archive, &format!("data/minecraft/worldgen/structure/{}.json", short(&id))) else { continue };
                let mut biomes = HashSet::new();
                match def.get("biomes") {
                    Some(Value::String(s)) if s.starts_with('#') => biome_tag(&archive, s, 0, &mut biomes),
                    Some(Value::String(s)) => {
                        biomes.insert(short(s).to_string());
                    }
                    Some(Value::Array(a)) => {
                        for b in a {
                            if let Some(s) = b.as_str() {
                                biomes.insert(short(s).to_string());
                            }
                        }
                    }
                    _ => {}
                }
                let kind = match short(def.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
                    "jigsaw" => {
                        let max_dist = match def.get("max_distance_from_center") {
                            Some(Value::Number(n)) => n.as_f64().unwrap_or(80.0) as i32,
                            Some(o) => o.get("horizontal").and_then(|h| h.as_f64()).unwrap_or(80.0) as i32,
                            None => 80,
                        };
                        reach = reach.max(max_dist / 16 + 2);
                        let anchor = |a: &Value| -> i32 {
                            if let Some(n) = a.get("absolute").and_then(|n| n.as_i64()) {
                                n as i32
                            } else if let Some(n) = a.get("above_bottom").and_then(|n| n.as_i64()) {
                                -64 + n as i32
                            } else if let Some(n) = a.get("below_top").and_then(|n| n.as_i64()) {
                                319 - n as i32
                            } else {
                                0
                            }
                        };
                        let h = def.get("start_height").cloned().unwrap_or(Value::Null);
                        let (lo, hi) = if h.get("min_inclusive").is_some() {
                            (anchor(h.get("min_inclusive").unwrap_or(&Value::Null)), anchor(h.get("max_inclusive").unwrap_or(&Value::Null)))
                        } else {
                            let a = anchor(&h);
                            (a, a)
                        };
                        let start = if def.get("project_start_to_heightmap").is_some() { StartY::Ground(lo) } else { StartY::Absolute(lo, hi.max(lo)) };
                        Kind::Jigsaw {
                            aliases: def.get("pool_aliases").and_then(|a| a.as_array()).cloned().unwrap_or_default(),
                            start,
                            start_pool: def.get("start_pool").and_then(|s| s.as_str()).unwrap_or("").to_string(),
                            size: def.get("size").and_then(|s| s.as_f64()).unwrap_or(6.0) as u32,
                            max_dist,
                            start_jigsaw: def.get("start_jigsaw_name").and_then(|s| s.as_str()).map(String::from),
                        }
                    }
                    "igloo" => Kind::Igloo,
                    "stronghold" => {
                        reach = reach.max(8);
                        Kind::Stronghold
                    }
                    "fortress" => {
                        reach = reach.max(6);
                        Kind::Fortress
                    }
                    "end_city" => {
                        reach = reach.max(3);
                        Kind::EndCity
                    }
                    "nether_fossil" => Kind::NetherFossil,
                    "ocean_monument" => {
                        reach = reach.max(4);
                        Kind::Monument
                    }
                    "woodland_mansion" => {
                        reach = reach.max(3);
                        Kind::Mansion
                    }
                    "buried_treasure" => Kind::BuriedTreasure,
                    "desert_pyramid" => Kind::DesertPyramid,
                    "jungle_temple" => Kind::JungleTemple,
                    "swamp_hut" => Kind::SwampHut,
                    "mineshaft" => {
                        reach = reach.max(6);
                        Kind::Mineshaft
                    }
                    "shipwreck" => Kind::Shipwreck { beached: def.get("is_beached").and_then(|b| b.as_bool()).unwrap_or(false) },
                    "ocean_ruin" => Kind::OceanRuin { warm: def.get("biome_temp").and_then(|b| b.as_str()) == Some("warm") },
                    "ruined_portal" => Kind::RuinedPortal,
                    _ => Kind::Unsupported,
                };
                structures.push((Def { biomes, kind }, e.get("weight").and_then(|w| w.as_f64()).unwrap_or(1.0) as i32));
            }
            if structures.iter().all(|(d, _)| matches!(d.kind, Kind::Unsupported)) {
                continue;
            }
            let rings = (placement == "concentric_rings").then(|| {
                let count = p.get("count").and_then(|x| x.as_f64()).unwrap_or(128.0) as usize;
                rings(seed as i64, count)
            });
            sets.push(Set {
                rings,
                spacing: p.get("spacing").and_then(|x| x.as_f64()).unwrap_or(32.0) as i32,
                separation: p.get("separation").and_then(|x| x.as_f64()).unwrap_or(8.0) as i32,
                salt: p.get("salt").and_then(|x| x.as_f64()).unwrap_or(0.0) as i32,
                triangular: p.get("spread_type").and_then(|x| x.as_str()) == Some("triangular"),
                frequency: p.get("frequency").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                structures,
                reach,
            });
        }
        Structures {
            archive,
            seed: seed as i64,
            sets,
            templates: Mutex::new(HashMap::new()),
            pools: Mutex::new(HashMap::new()),
            starts: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_count(&self) -> usize {
        self.sets.len()
    }

    fn template(&self, id: &str) -> Option<Arc<Template>> {
        let key = short(id).to_string();
        if let Some(t) = self.templates.lock().ok()?.get(&key) {
            return t.clone();
        }
        let t = self.archive.read(&format!("data/minecraft/structure/{key}.nbt")).and_then(|d| parse_template(&d)).map(Arc::new);
        if let Ok(mut m) = self.templates.lock() {
            m.insert(key, t.clone());
        }
        t
    }

    fn pool(&self, id: &str) -> Option<Arc<Pool>> {
        let key = short(id).to_string();
        if key == "empty" || key.is_empty() {
            return None;
        }
        if let Some(p) = self.pools.lock().ok()?.get(&key) {
            return p.clone();
        }
        let p = json(&self.archive, &format!("data/minecraft/worldgen/template_pool/{key}.json")).map(|v| {
            let mut elements = Vec::new();
            for e in v.get("elements").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                let weight = e.get("weight").and_then(|w| w.as_f64()).unwrap_or(1.0).clamp(1.0, 150.0) as usize;
                let el = e.get("element").cloned().unwrap_or(Value::Null);
                let el = if short(el.get("element_type").and_then(|t| t.as_str()).unwrap_or("")) == "list_pool_element" {
                    el.get("elements").and_then(|l| l.as_array()).and_then(|a| a.first()).cloned().unwrap_or(Value::Null)
                } else {
                    el
                };
                let item = match short(el.get("element_type").and_then(|t| t.as_str()).unwrap_or("")) {
                    "single_pool_element" | "legacy_single_pool_element" => el.get("location").and_then(|l| l.as_str()).map(|l| PoolElement {
                        template: short(l).to_string(),
                        terrain: el.get("projection").and_then(|p| p.as_str()) == Some("terrain_matching"),
                    }),
                    _ => None,
                };
                for _ in 0..weight {
                    elements.push(item.clone());
                }
            }
            let fallback = v.get("fallback").and_then(|f| f.as_str()).map(|f| short(f).to_string()).filter(|f| f != "empty");
            Arc::new(Pool { elements, fallback })
        });
        if let Ok(mut m) = self.pools.lock() {
            m.insert(key, p.clone());
        }
        p
    }

    /// A random template from a folder of them.
    fn pick_template(&self, folder: &str, filter: &dyn Fn(&str) -> bool, r: &mut Xoroshiro) -> Option<Arc<Template>> {
        let names: Vec<String> = self
            .archive
            .names_under(&format!("data/minecraft/structure/{folder}/"))
            .into_iter()
            .filter(|n| n.ends_with(".nbt") && filter(n.rsplit('/').next().unwrap_or("")))
            .collect();
        if names.is_empty() {
            return None;
        }
        let n = &names[r.next_int_bound(names.len() as i32) as usize];
        let id = n.trim_start_matches("data/minecraft/structure/").trim_end_matches(".nbt");
        self.template(id)
    }

    /// The pieces of one set's structure starting at chunk (`px`, `pz`).
    fn start(&self, g: &Generator, si: usize, px: i32, pz: i32) -> Arc<Vec<Piece>> {
        let d = g.dim as u8;
        if let Some(s) = self.starts.lock().ok().and_then(|m| m.get(&(d, si, px, pz)).cloned()) {
            return s;
        }
        let set = &self.sets[si];
        let mut r = Xoroshiro::from_seed((self.seed as u64) ^ ((px as i64 as u64).wrapping_mul(0x9E37_79B9) ^ (pz as i64 as u64).wrapping_mul(0x85EB_CA6B)) ^ (si as u64) << 40);
        let (bx, bz) = (px * 16 + 8, pz * 16 + 8);
        let ground = g.surface_height(bx, bz);
        let biome = g.biome(bx, ground, bz);
        let mut options: Vec<(Def, i32)> = set.structures.clone();
        let mut pieces = Vec::new();
        while !options.is_empty() {
            let total: i32 = options.iter().map(|o| o.1.max(1)).sum();
            let mut pick = r.next_int_bound(total.max(1));
            let mut idx = 0;
            for (i, o) in options.iter().enumerate() {
                pick -= o.1.max(1);
                if pick < 0 {
                    idx = i;
                    break;
                }
            }
            let (def, _) = options.remove(idx);
            if !def.biomes.contains(biome) {
                continue;
            }
            let rot = r.next_int_bound(4) as u8;
            let place = |t: Option<Arc<Template>>, y: i32, fill: bool| -> Vec<Piece> {
                t.map(|template| {
                    let s = template.size;
                    // Centred on the spot.
                    let c = crate::world::gen::structure::rotate_pos([s[0] / 2, 0, s[2] / 2], rot);
                    vec![Piece { template, origin: [bx - c[0], y, bz - c[2]], rot, terrain: false, fill }]
                })
                .unwrap_or_default()
            };
            let single = |t: Option<Arc<Template>>, y: i32| place(t, y, false);
            pieces = match &def.kind {
                Kind::Jigsaw { start_pool, size, max_dist, start_jigsaw, start, aliases } => {
                    let mut bound = HashMap::new();
                    bind_aliases(aliases, &mut r, &mut bound);
                    let lib = Lib { s: self, g, heights: RefCell::new(HashMap::new()), aliases: bound };
                    let y = match *start {
                        StartY::Ground(0) => None,
                        StartY::Ground(off) => Some(ground + off),
                        StartY::Absolute(lo, hi) => Some(lo + r.next_int_bound(hi - lo + 1)),
                    };
                    assemble(&lib, start_pool, bx, bz, y, *size, *max_dist, start_jigsaw.as_deref(), &mut r)
                }
                Kind::DesertPyramid => {
                    let (t, floor) = crate::world::gen::builtin::desert_pyramid();
                    place(Some(t), ground - 1 - floor, true)
                }
                Kind::JungleTemple => place(Some(crate::world::gen::builtin::jungle_temple(&mut r)), ground - 1, true),
                Kind::SwampHut => {
                    let (t, _) = crate::world::gen::builtin::swamp_hut();
                    place(Some(t), (ground - 1).max(g.sea_level - 2), true)
                }
                Kind::Mineshaft => {
                    let y = (-30 + r.next_int_bound(61)).min(ground - 15);
                    crate::world::gen::builtin::mineshaft(bx, y, bz, &mut r)
                }
                Kind::Igloo => place(self.template("igloo/top"), ground - 1, true),
                Kind::Stronghold => {
                    let y = (5 + r.next_int_bound(30)).min(ground - 20);
                    crate::world::gen::builtin::stronghold(bx, y, bz, &mut r)
                }
                Kind::Fortress => crate::world::gen::builtin::fortress(bx, 48 + r.next_int_bound(20), bz, &mut r),
                Kind::EndCity => place(Some(crate::world::gen::builtin::end_city(&mut r)), ground - 1, false),
                Kind::NetherFossil => {
                    let t = self.pick_template("nether_fossils", &|_| true, &mut r);
                    single(t, ground - 1)
                }
                Kind::Monument => place(Some(crate::world::gen::builtin::ocean_monument()), (ground - 1).min(g.sea_level - 24), false),
                Kind::Mansion => place(Some(crate::world::gen::builtin::woodland_mansion(&mut r)), ground - 1, true),
                Kind::BuriedTreasure => place(Some(crate::world::gen::builtin::buried_treasure()), ground - 4, false),
                Kind::Shipwreck { beached } => {
                    let t = self.pick_template("shipwreck", &|_| true, &mut r);
                    let sink = if *beached { 2 } else { 1 + r.next_int_bound(3) };
                    single(t, ground - sink)
                }
                Kind::OceanRuin { warm } => {
                    let warm = *warm;
                    let t = self.pick_template("underwater_ruin", &move |n| n.contains("warm") == warm, &mut r);
                    single(t, ground - 1)
                }
                Kind::RuinedPortal => {
                    let giant = r.next_float() < 0.05;
                    let t = self.pick_template("ruined_portal", &move |n| n.starts_with("giant") == giant, &mut r);
                    let sink = r.next_int_bound(3);
                    single(t, ground - 1 - sink)
                }
                Kind::Unsupported => Vec::new(),
            };
            if !pieces.is_empty() {
                break;
            }
        }
        let pieces = Arc::new(pieces);
        if let Ok(mut m) = self.starts.lock() {
            if m.len() > 4096 {
                m.clear();
            }
            m.insert((d, si, px, pz), pieces.clone());
        }
        pieces
    }
}

struct Lib<'a> {
    s: &'a Structures,
    g: &'a Generator,
    heights: RefCell<HashMap<(i32, i32), i32>>,
    aliases: HashMap<String, String>,
}

impl<'a> Library for Lib<'a> {
    fn pool(&self, id: &str) -> Option<Arc<Pool>> {
        match self.aliases.get(short(id)) {
            Some(real) => self.s.pool(real),
            None => self.s.pool(id),
        }
    }

    fn template(&self, id: &str) -> Option<Arc<Template>> {
        self.s.template(id)
    }

    fn height(&self, x: i32, z: i32) -> i32 {
        // Nearby columns share a height (it's costly to work out).
        let key = (x >> 1, z >> 1);
        if let Some(h) = self.heights.borrow().get(&key) {
            return *h;
        }
        let h = self.g.surface_height(x, z).max(self.g.sea_level);
        self.heights.borrow_mut().insert(key, h);
        h
    }
}

/// Where strongholds go: rings round the middle of the world, more in each
/// ring going out (3, 6, 10, 15, 21, 28, 36, then the rest), each ring
/// 3072 blocks further than the last.
pub fn rings(seed: i64, count: usize) -> Vec<(i32, i32)> {
    let mut r = crate::world::gen::rand::JavaRandom::new(seed);
    let per_ring = [3usize, 6, 10, 15, 21, 28, 36];
    let mut out = Vec::new();
    let mut ring = 0;
    while out.len() < count {
        let n = per_ring.get(ring).copied().unwrap_or(count - out.len()).min(count - out.len());
        let start = r.next_double() * std::f64::consts::TAU;
        for i in 0..n {
            let angle = start + i as f64 * std::f64::consts::TAU / n as f64 + (r.next_double() - 0.5) * 0.3;
            let dist = 2048.0 + 3072.0 * ring as f64 + (r.next_double() - 0.5) * 1536.0;
            out.push(((angle.cos() * dist / 16.0).round() as i32, (angle.sin() * dist / 16.0).round() as i32));
        }
        ring += 1;
    }
    out
}

/// Picks what each pool alias stands for this time (trial chambers).
fn bind_aliases(list: &[Value], r: &mut Xoroshiro, out: &mut HashMap<String, String>) {
    let weighted = |items: &[Value], r: &mut Xoroshiro| -> Option<Value> {
        let w = |v: &Value| v.get("weight").and_then(|x| x.as_i64()).unwrap_or(1).max(1) as i32;
        let total: i32 = items.iter().map(w).sum();
        if total <= 0 {
            return None;
        }
        let mut pick = r.next_int_bound(total);
        items.iter().find(|v| {
            pick -= w(v);
            pick < 0
        }).and_then(|v| v.get("data").cloned())
    };
    for a in list {
        match short(a.get("type").and_then(|t| t.as_str()).unwrap_or("")) {
            "direct" => {
                if let (Some(k), Some(t)) = (a.get("alias").and_then(|x| x.as_str()), a.get("target").and_then(|x| x.as_str())) {
                    out.insert(short(k).to_string(), short(t).to_string());
                }
            }
            "random" => {
                let targets = a.get("targets").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                if let (Some(k), Some(Value::String(t))) = (a.get("alias").and_then(|x| x.as_str()), weighted(&targets, r)) {
                    out.insert(short(k).to_string(), short(&t).to_string());
                }
            }
            "random_group" => {
                let groups = a.get("groups").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                if let Some(Value::Array(inner)) = weighted(&groups, r) {
                    bind_aliases(&inner, r, out);
                }
            }
            _ => {}
        }
    }
}

impl StructureSource for Structures {
    fn nearest_stronghold(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        self.sets
            .iter()
            .filter_map(|s| s.rings.as_ref())
            .flatten()
            .map(|&(cx, cz)| (cx * 16 + 8, cz * 16 + 8))
            .min_by_key(|&(bx, bz)| ((bx - x) as i64).pow(2) + ((bz - z) as i64).pow(2))
    }

    fn pieces_for(&self, g: &Generator, cx: i32, cz: i32) -> Vec<Piece> {
        let mut out = Vec::new();
        let chunk = crate::world::gen::structure::Bounds { min: [cx * 16, i32::MIN / 2, cz * 16], max: [cx * 16 + 15, i32::MAX / 2, cz * 16 + 15] };
        for (si, set) in self.sets.iter().enumerate() {
            if let Some(rings) = &set.rings {
                for &(px, pz) in rings {
                    if (px - cx).abs() <= set.reach && (pz - cz).abs() <= set.reach {
                        for p in self.start(g, si, px, pz).iter() {
                            if p.bounds().intersects(&chunk) {
                                out.push(p.clone());
                            }
                        }
                    }
                }
                continue;
            }
            let s = set.spacing.max(1);
            let reach = set.reach;
            for rx in (cx - reach).div_euclid(s)..=(cx + reach).div_euclid(s) {
                for rz in (cz - reach).div_euclid(s)..=(cz + reach).div_euclid(s) {
                    let (px, pz) = spread_chunk(self.seed, rx * s, rz * s, s, set.separation, set.salt, set.triangular);
                    if (px - cx).abs() > reach || (pz - cz).abs() > reach {
                        continue;
                    }
                    if !frequency_keeps(self.seed, set.salt, px, pz, set.frequency) {
                        continue;
                    }
                    for p in self.start(g, si, px, pz).iter() {
                        if p.bounds().intersects(&chunk) {
                            out.push(p.clone());
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn name(b: &mut Vec<u8>, n: &str) {
        b.extend((n.len() as u16).to_be_bytes());
        b.extend(n.as_bytes());
    }
    fn string(b: &mut Vec<u8>, key: &str, v: &str) {
        b.push(8);
        name(b, key);
        name(b, v);
    }
    fn int(b: &mut Vec<u8>, key: &str, v: i32) {
        b.push(3);
        name(b, key);
        b.extend(v.to_be_bytes());
    }
    fn ints(b: &mut Vec<u8>, key: &str, v: &[i32]) {
        b.push(9);
        name(b, key);
        b.push(3);
        b.extend((v.len() as i32).to_be_bytes());
        for x in v {
            b.extend(x.to_be_bytes());
        }
    }

    #[test]
    fn reads_a_saved_piece_with_a_jigsaw() {
        let mut b = vec![10];
        name(&mut b, "");
        ints(&mut b, "size", &[2, 1, 1]);
        b.push(9);
        name(&mut b, "palette");
        b.push(10);
        b.extend(2i32.to_be_bytes());
        string(&mut b, "Name", "minecraft:stone");
        b.push(0);
        string(&mut b, "Name", "minecraft:jigsaw");
        b.push(10);
        name(&mut b, "Properties");
        string(&mut b, "orientation", "east_up");
        b.push(0);
        b.push(0);
        b.push(9);
        name(&mut b, "blocks");
        b.push(10);
        b.extend(2i32.to_be_bytes());
        ints(&mut b, "pos", &[0, 0, 0]);
        int(&mut b, "state", 0);
        b.push(0);
        ints(&mut b, "pos", &[1, 0, 0]);
        int(&mut b, "state", 1);
        b.push(10);
        name(&mut b, "nbt");
        string(&mut b, "name", "minecraft:a");
        string(&mut b, "target", "minecraft:b");
        string(&mut b, "pool", "minecraft:p");
        string(&mut b, "final_state", "minecraft:oak_planks");
        string(&mut b, "joint", "rollable");
        b.push(0);
        b.push(0);
        b.push(0);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&b).unwrap();
        let t = parse_template(&gz.finish().unwrap()).unwrap();
        assert_eq!(t.size, [2, 1, 1]);
        assert_eq!(t.jigsaws.len(), 1);
        assert_eq!(t.jigsaws[0].front, Face::East);
        assert_eq!(t.jigsaws[0].target, "minecraft:b");
        let planks = crate::world::block::state_of("oak_planks", &[]).unwrap();
        assert!(t.blocks.contains(&([1, 0, 0], planks)));
        assert!(t.blocks.contains(&([0, 0, 0], 1)));
    }
}
