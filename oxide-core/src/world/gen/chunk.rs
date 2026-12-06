//! Building one chunk from the game's world settings: terrain from the
//! final density, water and lava, biomes from the climate, surface blocks
//! from the surface rules, then each decoration step's features.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use super::climate::{self, Entry, Target};
use super::density::{build_grid, Ctx, D};
use super::features::{Area, Heightmap, Placed};
use super::noise::NormalNoise;
use super::rand::Xoroshiro;
use super::surface::{self, Rule};
use crate::world::block::{block_index, shape, Shape};
use crate::world::chunk::{section_index, Section, SECTION_VOLUME};

/// What a biome brings: how warm it is, and its features per step.
#[derive(Default)]
pub struct BiomeInfo {
    pub temperature: f32,
    pub features: Vec<Vec<Arc<Placed>>>,
    pub feature_ids: HashSet<String>,
    /// Which of the generator's carvers cut through this biome.
    pub carvers: Vec<usize>,
}

/// Where structure pieces come from (the game's structure sets).
pub trait StructureSource: Send + Sync {
    /// Every piece that reaches into chunk (`cx`, `cz`).
    fn pieces_for(&self, g: &Generator, cx: i32, cz: i32) -> Vec<super::structure::Piece>;
    /// The nearest stronghold's middle (for eyes of ender).
    fn nearest_stronghold(&self, _x: i32, _z: i32) -> Option<(i32, i32)> {
        None
    }
}

/// Everything needed to build chunks, read from the game's data.
pub struct Generator {
    pub seed: u64,
    pub min_y: i32,
    pub height: i32,
    pub sea_level: i32,
    pub cell_w: i32,
    pub cell_h: i32,
    pub default_block: u16,
    pub default_fluid: u16,
    pub final_density: D,
    /// temperature, vegetation (humidity), continents, erosion, depth, ridges (weirdness).
    pub climate: [D; 6],
    pub surface_rule: Rule,
    pub surface_noise: Arc<NormalNoise>,
    pub surface_secondary: Arc<NormalNoise>,
    pub info_noise: Arc<NormalNoise>,
    pub biomes: Vec<Entry>,
    pub biome_info: HashMap<String, BiomeInfo>,
    pub bands: Vec<u16>,
    pub lava: u16,
    pub water: u16,
    pub ice: u16,
    pub snow: u16,
    pub dirt: u16,
    pub structures: Option<Arc<dyn StructureSource>>,
    /// Which dimension this makes.
    pub dim: super::Dim,
    /// Water in caves below the sea line only where open to the sky (the
    /// overworld); without, every hollow below it fills (the Nether).
    pub aquifers: bool,
    /// Caves and ravines (the game's configured carvers).
    pub carvers: Vec<super::carver::Carver>,
    pub tunnels: super::carver::TunnelCache,
    /// The biome at each chunk's middle (where its tunnels start).
    pub start_biomes: Mutex<HashMap<(i32, i32), &'static str>>,
}

struct ChunkArea<'a> {
    g: &'a Generator,
    cx: i32,
    cz: i32,
    sections: Vec<Option<Section>>,
    /// The surface biome of each 4×4 column group.
    biomes: [&'static str; 16],
}

impl<'a> ChunkArea<'a> {
    fn local(&self, x: i32, y: i32, z: i32) -> Option<(usize, usize, usize, usize)> {
        let (lx, lz) = (x - self.cx * 16, z - self.cz * 16);
        let ly = y - self.g.min_y;
        if !(0..16).contains(&lx) || !(0..16).contains(&lz) || ly < 0 || ly >= self.g.height {
            return None;
        }
        Some(((ly >> 4) as usize, lx as usize, (ly & 15) as usize, lz as usize))
    }

    fn biome_at(&self, x: i32, z: i32) -> &'static str {
        let (lx, lz) = ((x - self.cx * 16).clamp(0, 15), (z - self.cz * 16).clamp(0, 15));
        self.biomes[((lz >> 2) * 4 + (lx >> 2)) as usize]
    }

    fn temperature(&self, biome: &str) -> f32 {
        self.g.biome_info.get(biome).map(|b| b.temperature).unwrap_or(0.8)
    }
}

impl<'a> Area for ChunkArea<'a> {
    fn get(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        let (s, lx, ly, lz) = self.local(x, y, z)?;
        Some(self.sections[s].as_ref().map(|sec| sec[section_index(lx, ly, lz)]).unwrap_or(0))
    }

    fn set(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if let Some((s, lx, ly, lz)) = self.local(x, y, z) {
            let sec = self.sections[s].get_or_insert_with(|| Box::new([0u16; SECTION_VOLUME]));
            sec[section_index(lx, ly, lz)] = state;
        }
    }

    fn height(&self, map: Heightmap, x: i32, z: i32) -> i32 {
        let top = self.g.min_y + self.g.height - 1;
        for y in (self.g.min_y..=top).rev() {
            let Some(s) = self.get(x, y, z) else { return self.g.min_y };
            if s == 0 {
                continue;
            }
            let blocks = match map {
                Heightmap::WorldSurface => true,
                Heightmap::MotionBlocking => shape(s) != Shape::Hidden || shape(s).is_liquid(),
                Heightmap::OceanFloor => self.is_solid(s),
            };
            if blocks {
                return y + 1;
            }
        }
        self.g.min_y
    }

    fn biome_has(&self, x: i32, z: i32, feature: &str) -> bool {
        self.g.biome_info.get(self.biome_at(x, z)).map(|b| b.feature_ids.contains(feature)).unwrap_or(false)
    }

    fn noise(&self, x: f64, z: f64) -> f64 {
        self.g.info_noise.value(x, 0.0, z)
    }

    fn cold(&self, x: i32, y: i32, z: i32) -> bool {
        let t = self.temperature(self.biome_at(x, z)) - ((y - 80).max(0) as f32) * 0.001_25;
        t < 0.15
    }

    fn min_y(&self) -> i32 {
        self.g.min_y
    }

    fn world_height(&self) -> i32 {
        self.g.height
    }

    fn is_air(&self, s: u16) -> bool {
        s == 0 || matches!(crate::world::blocks::BLOCKS[block_index(s as u32)].name, "air" | "cave_air" | "void_air")
    }

    fn is_water(&self, s: u16) -> bool {
        shape(s) == Shape::Water
    }

    fn is_solid(&self, s: u16) -> bool {
        !self.is_air(s) && !shape(s).is_liquid() && shape(s) != Shape::Hidden
    }

    fn is_soil(&self, s: u16) -> bool {
        matches!(
            crate::world::blocks::BLOCKS[block_index(s as u32)].name,
            "grass_block" | "dirt" | "coarse_dirt" | "podzol" | "rooted_dirt" | "moss_block" | "mycelium" | "mud" | "muddy_mangrove_roots"
                | "sand" | "red_sand" | "farmland" | "pale_moss_block"
        )
    }

    fn is_replaceable(&self, s: u16) -> bool {
        let name = crate::world::blocks::BLOCKS[block_index(s as u32)].name;
        self.is_air(s)
            || matches!(name, "short_grass" | "tall_grass" | "fern" | "large_fern" | "snow" | "vine" | "dead_bush" | "water")
            || name.ends_with("_leaves")
    }

    fn block_index(&self, s: u16) -> usize {
        block_index(s as u32)
    }

    fn needs_soil(&self, s: u16) -> bool {
        let name = crate::world::blocks::BLOCKS[block_index(s as u32)].name;
        matches!(shape(s), Shape::Hidden) && !name.contains("snow") && !name.contains("vine") && !name.contains("lichen")
    }

    fn special(&self, name: &str) -> u16 {
        match name {
            "ice" => self.g.ice,
            "snow" => self.g.snow,
            "water" => self.g.water,
            "dirt" => self.g.dirt,
            other => crate::world::block::state_of(other, &[]).unwrap_or(0),
        }
    }
}

impl Generator {
    fn climate_at(&self, x: i32, y: i32, z: i32, ctx: &Ctx) -> Target {
        let v: Vec<f64> = self.climate.iter().map(|d| d.eval(x, y, z, ctx)).collect();
        Target::new(v[0], v[1], v[2], v[3], v[4], v[5])
    }

    fn start_biome(&self, sx: i32, sz: i32) -> &'static str {
        if let Some(b) = self.start_biomes.lock().ok().and_then(|m| m.get(&(sx, sz)).copied()) {
            return b;
        }
        let b = self.biome(sx * 16 + 8, self.sea_level - 10, sz * 16 + 8);
        if let Ok(mut m) = self.start_biomes.lock() {
            if m.len() > 16384 {
                m.clear();
            }
            m.insert((sx, sz), b);
        }
        b
    }

    /// Cuts the tunnels and ravines that reach this chunk.
    fn carve(&self, area: &mut ChunkArea, cx: i32, cz: i32) {
        use super::carver::{tunnels, REACH};
        let (x0, z0) = (cx * 16, cz * 16);
        let air = 0u16;
        for sx in cx - REACH..=cx + REACH {
            for sz in cz - REACH..=cz + REACH {
                let biome = self.start_biome(sx, sz);
                let Some(info) = self.biome_info.get(biome) else { continue };
                for &ci in &info.carvers {
                    let Some(c) = self.carvers.get(ci) else { continue };
                    let blobs = self.tunnels.get((ci, sx, sz), || tunnels(c, self.seed, ci as u64 * 0x9E37_79B9, sx, sz, self.min_y, self.height));
                    for b in blobs.iter() {
                        if b.x + b.rh < x0 as f64 - 1.0 || b.x - b.rh > x0 as f64 + 17.0 || b.z + b.rh < z0 as f64 - 1.0 || b.z - b.rh > z0 as f64 + 17.0 {
                            continue;
                        }
                        let (xa, xb) = (((b.x - b.rh).floor() as i32).max(x0), ((b.x + b.rh).ceil() as i32).min(x0 + 15));
                        let (za, zb) = (((b.z - b.rh).floor() as i32).max(z0), ((b.z + b.rh).ceil() as i32).min(z0 + 15));
                        let (ya, yb) = (((b.y - b.rv).floor() as i32).max(self.min_y + 1), ((b.y + b.rv).ceil() as i32).min(self.min_y + self.height - 1));
                        for x in xa..=xb {
                            let dx = (x as f64 + 0.5 - b.x) / b.rh;
                            for z in za..=zb {
                                let dz = (z as f64 + 0.5 - b.z) / b.rh;
                                if dx * dx + dz * dz >= 1.0 {
                                    continue;
                                }
                                for y in ya..=yb {
                                    let dy = (y as f64 + 0.5 - b.y) / b.rv;
                                    if dy <= b.floor || dx * dx + dy * dy + dz * dz >= 1.0 {
                                        continue;
                                    }
                                    let Some(s) = area.get(x, y, z) else { continue };
                                    if s == 0 || !area.is_solid(s) || crate::world::block::block_of(s as u32).hardness < 0.0 {
                                        continue;
                                    }
                                    // Keep water where it is: no carving next to it.
                                    let wet = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 0, -1)]
                                        .iter()
                                        .any(|(ox, oy, oz)| area.get(x + ox, y + oy, z + oz).map_or(false, |n| area.is_water(n)));
                                    if wet {
                                        continue;
                                    }
                                    area.set(x, y, z, if y <= c.lava_level { self.lava } else { air });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The ground height (first block above solid ground) at a column,
    /// worked out from the density alone (for structures beyond this chunk).
    pub fn surface_height(&self, x: i32, z: i32) -> i32 {
        let ctx = Ctx::new(None);
        // The Nether has a roof: the first floor below it, above the lava.
        if !self.aquifers {
            let solid = |y: i32| self.final_density.eval(x, y, z, &ctx) > 0.0;
            let mut y = self.sea_level + 70;
            while y > self.sea_level {
                if !solid(y) && solid(y - 1) {
                    return y;
                }
                y -= 1;
            }
            return self.sea_level + 1;
        }
        let top = (self.min_y + self.height - 1).min(256);
        let mut y = top;
        while y > self.min_y {
            if self.final_density.eval(x, y, z, &ctx) > 0.0 {
                // Back up to the exact top.
                let mut yy = (y + 7).min(top);
                while yy > y && self.final_density.eval(x, yy, z, &ctx) <= 0.0 {
                    yy -= 1;
                }
                return yy + 1;
            }
            y -= 8;
        }
        self.min_y
    }

    /// The biome at a block (sampled at quarter resolution, like the game).
    pub fn biome(&self, x: i32, y: i32, z: i32) -> &'static str {
        if self.dim == super::Dim::End {
            // The main island in the middle; out beyond, by how much land
            // the islands make there.
            let (cx, cz) = ((x >> 4) as i64, (z >> 4) as i64);
            if cx * cx + cz * cz <= 4096 {
                return "the_end";
            }
            let h = super::density::end_islands_at(((x >> 4) * 2 + 1) * 8, ((z >> 4) * 2 + 1) * 8);
            return if h > 0.25 {
                "end_highlands"
            } else if h >= -0.0625 {
                "end_midlands"
            } else if h < -0.21875 {
                "small_end_islands"
            } else {
                "end_barrens"
            };
        }
        let ctx = Ctx::new(None);
        let t = self.climate_at((x >> 2) << 2, (y >> 2) << 2, (z >> 2) << 2, &ctx);
        climate::pick(&self.biomes, &t)
    }

    pub fn generate(&self, cx: i32, cz: i32) -> Vec<Option<Section>> {
        self.generate_with_loot(cx, cz).0
    }

    /// A chunk, and the chests in it that structures want filled from loot
    /// tables (position, table).
    pub fn generate_with_loot(&self, cx: i32, cz: i32) -> (Vec<Option<Section>>, Vec<((i32, i32, i32), String)>) {
        let mut loot = Vec::new();
        let count = (self.height / 16) as usize;
        let mut area = ChunkArea { g: self, cx, cz, sections: (0..count).map(|_| None).collect(), biomes: ["plains"; 16] };
        let (bx, bz) = (cx * 16, cz * 16);

        // 1. Terrain: solid where the final density is above zero.
        let grid = build_grid(&[self.final_density.clone()], cx, cz, self.min_y, self.height, self.cell_w, self.cell_h);
        let ctx = Ctx::new(Some(&grid));
        let top_y = self.min_y + self.height - 1;
        let lava_level = self.min_y + 10;
        for lx in 0..16 {
            for lz in 0..16 {
                let (x, z) = (bx + lx, bz + lz);
                let mut open = true;
                for y in (self.min_y..=top_y).rev() {
                    let d = self.final_density.eval(x, y, z, &ctx);
                    let state = if d > 0.0 {
                        open = false;
                        self.default_block
                    } else if y < self.sea_level && (open || !self.aquifers) {
                        // No aquifers (the Nether): every hollow below the
                        // sea line is the sea (of lava).
                        self.default_fluid
                    } else if y < lava_level && self.aquifers {
                        self.lava
                    } else {
                        0
                    };
                    if state != 0 {
                        area.set(x, y, z, state);
                    }
                }
            }
        }

        // 2. Biomes, at each 4×4 group's surface.
        let cctx = Ctx::new(None);
        for gz in 0..4 {
            for gx in 0..4 {
                let (x, z) = (bx + gx * 4, bz + gz * 4);
                let y = area.height(Heightmap::OceanFloor, x + 2, z + 2);
                area.biomes[(gz * 4 + gx) as usize] = if self.dim == crate::world::gen::Dim::End {
                    self.biome(x, y, z)
                } else {
                    let t = self.climate_at(x, (y >> 2) << 2, z, &cctx);
                    climate::pick(&self.biomes, &t)
                };
            }
        }

        // 3. Surface blocks.
        let mut heights = [[0i32; 16]; 16];
        for lx in 0..16 {
            for lz in 0..16 {
                heights[lz as usize][lx as usize] = area.height(Heightmap::WorldSurface, bx + lx, bz + lz);
            }
        }
        let mut underground: HashMap<(i32, i32, i32), &'static str> = HashMap::new();
        for lx in 0..16 {
            for lz in 0..16 {
                let (x, z) = (bx + lx, bz + lz);
                let h = |dx: i32, dz: i32| heights[(lz + dz).clamp(0, 15) as usize][(lx + dx).clamp(0, 15) as usize];
                let steep = h(0, 1) >= h(0, -1) + 4 || h(-1, 0) >= h(1, 0) + 4;
                let surface_biome = area.biome_at(x, z);
                let jitter = Xoroshiro::from_seed(self.seed ^ ((x as i64 as u64).wrapping_mul(0x9E37) ^ (z as i64 as u64).wrapping_mul(0x85EB))).next_double();
                let surface_depth = (self.surface_noise.value(x as f64, 0.0, z as f64) * 2.75 + 3.0 + jitter * 0.25) as i32;
                let secondary = self.surface_secondary.value(x as f64, 0.0, z as f64);
                let min_surface = heights[lz as usize][lx as usize] - 8;
                let mut stone_above = 0;
                let mut water_height = i32::MIN;
                let mut run_bottom = i32::MAX;
                let start = heights[lz as usize][lx as usize];
                for y in (self.min_y..=start).rev() {
                    let Some(s) = area.get(x, y, z) else { continue };
                    if s == 0 {
                        stone_above = 0;
                        water_height = i32::MIN;
                        continue;
                    }
                    if shape(s).is_liquid() {
                        if water_height == i32::MIN {
                            water_height = y + 1;
                        }
                        continue;
                    }
                    if run_bottom >= y {
                        run_bottom = self.min_y - 1;
                        for yy in (self.min_y - 1..y).rev() {
                            match area.get(x, yy, z) {
                                Some(b) if b != 0 && !shape(b).is_liquid() => {}
                                _ => {
                                    run_bottom = yy + 1;
                                    break;
                                }
                            }
                        }
                    }
                    stone_above += 1;
                    if s != self.default_block {
                        continue;
                    }
                    // Deep down, look up the cave biome (lush caves, deep dark…).
                    let biome = if y < start - 12 {
                        *underground.entry((x >> 4, y >> 4, z >> 4)).or_insert_with(|| {
                            let t = self.climate_at(bx + 8, ((y >> 4) << 4) + 8, bz + 8, &cctx);
                            climate::pick(&self.biomes, &t)
                        })
                    } else {
                        surface_biome
                    };
                    let temp = area.temperature(biome) - ((y - 80).max(0) as f32) * 0.001_25;
                    let c = surface::Ctx {
                        x,
                        y,
                        z,
                        min_y: self.min_y,
                        height: self.height,
                        biome,
                        surface_depth,
                        surface_secondary: secondary,
                        stone_above,
                        stone_below: y - run_bottom + 1,
                        water_height,
                        min_surface,
                        steep,
                        cold: temp < 0.15,
                        bands: &self.bands,
                    };
                    if let Some(new) = self.surface_rule.apply(&c) {
                        area.set(x, y, z, new);
                    }
                }
            }
        }

        // Caves and ravines.
        if !self.carvers.is_empty() {
            self.carve(&mut area, cx, cz);
        }

        // 4. Structures (villages, shipwrecks…) reaching into this chunk.
        if let Some(src) = &self.structures {
            let pieces = src.pieces_for(self, cx, cz);
            if !pieces.is_empty() {
                let mut ground = [[0i32; 16]; 16];
                for lx in 0..16 {
                    for lz in 0..16 {
                        ground[lz as usize][lx as usize] = area.height(Heightmap::OceanFloor, bx + lx, bz + lz).max(self.sea_level);
                    }
                }
                let mut site = SiteView { area: &mut area, ground, loot: Vec::new() };
                for p in &pieces {
                    super::structure::place_piece(p, &mut site);
                }
                loot = site.loot;
            }
        }

        // 5. Features, step by step, from every biome in the chunk.
        let mut present: Vec<&'static str> = area.biomes.to_vec();
        present.sort();
        present.dedup();
        let steps = present.iter().filter_map(|b| self.biome_info.get(*b)).map(|i| i.features.len()).max().unwrap_or(0);
        let deco = decoration_seed(self.seed, bx, bz);
        for step in 0..steps {
            let mut list: Vec<Arc<Placed>> = Vec::new();
            let mut seen = HashSet::new();
            for b in &present {
                if let Some(info) = self.biome_info.get(*b) {
                    if let Some(fs) = info.features.get(step) {
                        for f in fs {
                            if seen.insert(f.id.clone()) {
                                list.push(f.clone());
                            }
                        }
                    }
                }
            }
            for (index, f) in list.iter().enumerate() {
                let mut r = Xoroshiro::from_seed(deco.wrapping_add(index as u64).wrapping_add(10000 * step as u64));
                f.place(&mut area, &mut r, (bx, 0, bz));
            }
        }
        (area.sections, loot)
    }
}

struct SiteView<'a, 'b> {
    area: &'a mut ChunkArea<'b>,
    ground: [[i32; 16]; 16],
    loot: Vec<((i32, i32, i32), String)>,
}

impl<'a, 'b> super::structure::Site for SiteView<'a, 'b> {
    fn chunk(&self) -> (i32, i32) {
        (self.area.cx, self.area.cz)
    }
    fn set(&mut self, x: i32, y: i32, z: i32, state: u16) {
        self.area.set(x, y, z, state);
    }
    fn get(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        self.area.get(x, y, z)
    }
    fn surface(&self, x: i32, z: i32) -> i32 {
        let (lx, lz) = ((x - self.area.cx * 16).clamp(0, 15), (z - self.area.cz * 16).clamp(0, 15));
        self.ground[lz as usize][lx as usize]
    }
    fn filler(&self) -> u16 {
        self.area.g.dirt
    }
    fn loot(&mut self, x: i32, y: i32, z: i32, table: &str) {
        self.loot.push(((x, y, z), table.to_string()));
    }
}

/// A chunk's decoration seed, as the game makes it from the world seed.
pub fn decoration_seed(seed: u64, x: i32, z: i32) -> u64 {
    let mut r = Xoroshiro::from_seed(seed);
    let a = r.next_u64() | 1;
    let b = r.next_u64() | 1;
    ((x as i64 as u64).wrapping_mul(a).wrapping_add((z as i64 as u64).wrapping_mul(b))) ^ seed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::state_of;
    use crate::world::gen::density::Df;
    use crate::world::gen::features::{Feature, IntP, OreTarget, Placement};
    use crate::world::gen::surface::Cond;

    #[test]
    fn builds_a_simple_world() {
        let s = |n: &str| state_of(n, &[]).unwrap();
        let world = Xoroshiro::from_seed(1).fork_positional();
        let noise = Arc::new(NormalNoise::named(&world, "minecraft:surface", -6, &[1.0, 1.0, 1.0]));
        // Solid below y 64, air above.
        let density: D = Arc::new(Df::YGradient { from_y: 0, to_y: 128, from_value: 1.0, to_value: -1.0 });
        let zero: D = Df::constant(0.0);
        let floor = Cond::StoneDepth { offset: 0, add_surface_depth: false, secondary_range: 0, ceiling: false };
        let rule = Rule::If(floor, Box::new(Rule::Block(s("grass_block"))));
        let ore = Arc::new(Placed {
            id: "minecraft:ore_coal".into(),
            feature: Arc::new(Feature::Ore {
                size: 17,
                discard: 0.0,
                targets: vec![(OreTarget::Blocks(vec![block_index(s("stone") as u32)]), s("coal_ore"))],
            }),
            placement: vec![Placement::Count(IntP::Const(20)), Placement::InSquare, Placement::Height(crate::world::gen::features::HeightP::Uniform(
                crate::world::gen::surface::Anchor::Absolute(0),
                crate::world::gen::surface::Anchor::Absolute(50),
            ))],
        });
        let mut info = HashMap::new();
        info.insert("plains".to_string(), BiomeInfo { temperature: 0.8, features: vec![vec![ore]], feature_ids: HashSet::new(), carvers: Vec::new() });
        let g = Generator {
            seed: 1,
            min_y: -64,
            height: 384,
            sea_level: 63,
            cell_w: 4,
            cell_h: 8,
            default_block: s("stone"),
            default_fluid: s("water"),
            final_density: density,
            climate: [zero.clone(), zero.clone(), Df::constant(0.3), Df::constant(0.3), zero.clone(), Df::constant(-0.2)],
            surface_rule: rule,
            surface_noise: noise.clone(),
            surface_secondary: noise.clone(),
            info_noise: noise,
            biomes: vec![climate::Entry { params: [climate::Span { min: -10000, max: 10000 }; 6], offset: 0, biome: "plains" }],
            biome_info: info,
            bands: vec![],
            lava: s("lava"),
            water: s("water"),
            ice: s("ice"),
            snow: s("snow"),
            dirt: s("dirt"),
            structures: None,
            dim: crate::world::gen::Dim::Overworld,
            aquifers: true,
            carvers: Vec::new(),
            tunnels: Default::default(),
            start_biomes: Default::default(),
        };
        let sections = g.generate(0, 0);
        let at = |x: usize, y: i32, z: usize| {
            let ly = (y + 64) as usize;
            sections[ly >> 4].as_ref().map(|sec| sec[section_index(x, ly & 15, z)]).unwrap_or(0)
        };
        assert_eq!(at(5, 63, 5), s("grass_block"));
        assert_eq!(at(5, 64, 5), 0);
        assert_eq!(at(5, 40, 5), s("stone"));
        assert_eq!(at(5, -60, 5), s("stone"));
        let coal = (0..16).flat_map(|x| (0..16).flat_map(move |z| (0..50).map(move |y| (x, y, z)))).filter(|&(x, y, z)| at(x, y, z) == s("coal_ore")).count();
        assert!(coal > 50, "coal blocks: {coal}");
        assert_eq!(g.biome(0, 64, 0), "plains");
    }
}
