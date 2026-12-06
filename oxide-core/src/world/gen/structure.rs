//! Structures: where they go (the game's spacing/separation/salt rules),
//! their saved building pieces ("templates"), turning pieces, joining
//! pieces at their jigsaw blocks into villages, and placing it all into
//! the chunks being built.

use std::sync::Arc;

use super::rand::{JavaRandom, Xoroshiro};
use crate::world::block::{state_of, state_props};
use crate::world::blocks::BLOCKS;

// ---------------------------------------------------------------- placement

/// The chunk a random-spread structure set picks in the grid cell that
/// contains chunk (`cx`, `cz`).
pub fn spread_chunk(seed: i64, cx: i32, cz: i32, spacing: i32, separation: i32, salt: i32, triangular: bool) -> (i32, i32) {
    let (rx, rz) = (cx.div_euclid(spacing), cz.div_euclid(spacing));
    let mut r = JavaRandom::new(large_feature_seed(seed, rx, rz, salt));
    let k = (spacing - separation).max(1);
    let mut pick = || {
        if triangular {
            (r.next_int_bound(k) + r.next_int_bound(k)) / 2
        } else {
            r.next_int_bound(k)
        }
    };
    let ox = pick();
    let oz = pick();
    (rx * spacing + ox, rz * spacing + oz)
}

fn large_feature_seed(seed: i64, x: i32, z: i32, salt: i32) -> i64 {
    (x as i64).wrapping_mul(341_873_128_712).wrapping_add((z as i64).wrapping_mul(132_897_987_541)).wrapping_add(seed).wrapping_add(salt as i64)
}

/// For sets that only sometimes place: does this chunk keep its structure?
pub fn frequency_keeps(seed: i64, salt: i32, cx: i32, cz: i32, frequency: f32) -> bool {
    if frequency >= 1.0 {
        return true;
    }
    let mut r = JavaRandom::new(large_feature_seed(seed, salt, cx, cz));
    r.next_float() < frequency
}

// ---------------------------------------------------------------- templates

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Face {
    pub fn from_name(s: &str) -> Option<Face> {
        Some(match s {
            "down" => Face::Down,
            "up" => Face::Up,
            "north" => Face::North,
            "south" => Face::South,
            "west" => Face::West,
            "east" => Face::East,
            _ => return None,
        })
    }

    pub fn offset(self) -> [i32; 3] {
        match self {
            Face::Down => [0, -1, 0],
            Face::Up => [0, 1, 0],
            Face::North => [0, 0, -1],
            Face::South => [0, 0, 1],
            Face::West => [-1, 0, 0],
            Face::East => [1, 0, 0],
        }
    }

    pub fn opposite(self) -> Face {
        match self {
            Face::Down => Face::Up,
            Face::Up => Face::Down,
            Face::North => Face::South,
            Face::South => Face::North,
            Face::West => Face::East,
            Face::East => Face::West,
        }
    }

    /// Turned `rot` quarter turns clockwise (seen from above).
    pub fn rotate(self, rot: u8) -> Face {
        let mut f = self;
        for _ in 0..rot % 4 {
            f = match f {
                Face::North => Face::East,
                Face::East => Face::South,
                Face::South => Face::West,
                Face::West => Face::North,
                other => other,
            };
        }
        f
    }

    pub fn name(self) -> &'static str {
        match self {
            Face::Down => "down",
            Face::Up => "up",
            Face::North => "north",
            Face::South => "south",
            Face::West => "west",
            Face::East => "east",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Jigsaw {
    pub pos: [i32; 3],
    pub front: Face,
    pub top: Face,
    pub name: String,
    pub target: String,
    pub pool: String,
    pub rollable: bool,
    pub priority: i32,
}

/// A saved building piece.
#[derive(Clone, Debug, Default)]
pub struct Template {
    pub size: [i32; 3],
    /// Blocks to place (structure voids left out; jigsaws already turned
    /// into what they leave behind).
    pub blocks: Vec<([i32; 3], u16)>,
    pub jigsaws: Vec<Jigsaw>,
    /// Chests (and the like) that get filled from a loot table.
    pub loot: Vec<([i32; 3], String)>,
}

/// A point turned `rot` quarter turns clockwise about the origin.
pub fn rotate_pos(p: [i32; 3], rot: u8) -> [i32; 3] {
    match rot % 4 {
        1 => [-p[2], p[1], p[0]],
        2 => [-p[0], p[1], -p[2]],
        3 => [p[2], p[1], -p[0]],
        _ => p,
    }
}

/// A block state turned with its piece (facing, axis, rotation, and the
/// north/east/south/west sides of fences, panes and walls).
pub fn rotate_state(state: u16, rot: u8) -> u16 {
    let rot = rot % 4;
    if rot == 0 || state == 0 {
        return state;
    }
    let props = state_props(state as u32);
    if props.is_empty() {
        return state;
    }
    let name = BLOCKS[crate::world::block::block_index(state as u32)].name;
    let sides = ["north", "east", "south", "west"];
    let mut changed: Vec<(String, String)> = Vec::new();
    for (k, v) in &props {
        let new_v: String = match *k {
            "facing" | "horizontal_facing" => Face::from_name(v).map(|f| f.rotate(rot).name().to_string()).unwrap_or(v.to_string()),
            "axis" if rot % 2 == 1 => match *v {
                "x" => "z".into(),
                "z" => "x".into(),
                o => o.into(),
            },
            "rotation" => v.parse::<i32>().map(|r| ((r + 4 * rot as i32) % 16).to_string()).unwrap_or(v.to_string()),
            "shape" if rot % 2 == 1 && (*v == "north_south" || *v == "east_west") => {
                if *v == "north_south" { "east_west".into() } else { "north_south".into() }
            }
            _ => v.to_string(),
        };
        changed.push((k.to_string(), new_v));
    }
    // Side properties move round.
    let side_vals: Vec<Option<String>> = sides.iter().map(|s| changed.iter().find(|(k, _)| k == s).map(|(_, v)| v.clone())).collect();
    if side_vals.iter().any(|v| v.is_some()) {
        for (i, s) in sides.iter().enumerate() {
            let from = (i + 4 - rot as usize) % 4;
            if let (Some(slot), Some(v)) = (changed.iter_mut().find(|(k, _)| k == s), side_vals[from].clone()) {
                slot.1 = v;
            }
        }
    }
    let refs: Vec<(&str, &str)> = changed.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    state_of(name, &refs).unwrap_or(state)
}

/// A state written like "minecraft:oak_log[axis=y]".
pub fn parse_state_string(s: &str) -> u16 {
    let (name, props) = match s.split_once('[') {
        Some((n, p)) => (n, p.trim_end_matches(']')),
        None => (s, ""),
    };
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let pairs: Vec<(&str, &str)> = props.split(',').filter_map(|p| p.split_once('=')).collect();
    state_of(name, &pairs).or_else(|| state_of(name, &[])).unwrap_or(0)
}

// ---------------------------------------------------------------- pieces

/// A placed piece: a template, where its corner (0,0,0) lands, and how
/// it's turned. Terrain-matching pieces (village streets) follow the
/// ground instead of a fixed height.
#[derive(Clone, Debug)]
pub struct Piece {
    pub template: Arc<Template>,
    pub origin: [i32; 3],
    pub rot: u8,
    pub terrain: bool,
    /// Fill the air under its bottom so it doesn't float (surface ones).
    pub fill: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl Bounds {
    pub fn intersects(&self, o: &Bounds) -> bool {
        (0..3).all(|i| self.min[i] <= o.max[i] && self.max[i] >= o.min[i])
    }

    pub fn inside_xz(&self, o: &Bounds) -> bool {
        self.min[0] >= o.min[0] && self.max[0] <= o.max[0] && self.min[2] >= o.min[2] && self.max[2] <= o.max[2]
    }
}

impl Piece {
    pub fn world(&self, p: [i32; 3]) -> [i32; 3] {
        let r = rotate_pos(p, self.rot);
        [self.origin[0] + r[0], self.origin[1] + r[1], self.origin[2] + r[2]]
    }

    pub fn bounds(&self) -> Bounds {
        let s = self.template.size;
        let a = self.world([0, 0, 0]);
        let b = self.world([s[0] - 1, s[1] - 1, s[2] - 1]);
        Bounds { min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])] }
    }
}

/// Where pieces get placed.
pub trait Site {
    fn chunk(&self) -> (i32, i32);
    fn set(&mut self, x: i32, y: i32, z: i32, state: u16);
    fn get(&self, x: i32, y: i32, z: i32) -> Option<u16>;
    /// The first free block above the ground at a column of this chunk.
    fn surface(&self, x: i32, z: i32) -> i32;
    fn filler(&self) -> u16;
    /// A chest here gets filled from this loot table when first opened.
    fn loot(&mut self, _x: i32, _y: i32, _z: i32, _table: &str) {}
}

/// Puts the parts of a piece that fall in this chunk.
pub fn place_piece(piece: &Piece, site: &mut dyn Site) {
    let (cx, cz) = site.chunk();
    let chunk = Bounds { min: [cx * 16, i32::MIN / 2, cz * 16], max: [cx * 16 + 15, i32::MAX / 2, cz * 16 + 15] };
    if !piece.bounds().intersects(&chunk) {
        return;
    }
    let mut bottoms: Vec<(i32, i32, i32)> = Vec::new();
    for (p, state) in &piece.template.blocks {
        let w = piece.world(*p);
        if w[0] < chunk.min[0] || w[0] > chunk.max[0] || w[2] < chunk.min[2] || w[2] > chunk.max[2] {
            continue;
        }
        let y = if piece.terrain { site.surface(w[0], w[2]) - 1 + p[1] } else { w[1] };
        site.set(w[0], y, w[2], rotate_state(*state, piece.rot));
        if piece.fill && !piece.terrain && p[1] == 0 && *state != 0 {
            bottoms.push((w[0], y, w[2]));
        }
    }
    for (p, table) in &piece.template.loot {
        let w = piece.world(*p);
        if w[0] < chunk.min[0] || w[0] > chunk.max[0] || w[2] < chunk.min[2] || w[2] > chunk.max[2] {
            continue;
        }
        let y = if piece.terrain { site.surface(w[0], w[2]) - 1 + p[1] } else { w[1] };
        site.loot(w[0], y, w[2], table);
    }
    // Fill under the bottom of fixed-height pieces so they don't float.
    let filler = site.filler();
    for (x, y, z) in bottoms {
        for d in 1..=8 {
            match site.get(x, y - d, z) {
                Some(0) => site.set(x, y - d, z, filler),
                _ => break,
            }
        }
    }
}

// ---------------------------------------------------------------- jigsaw

#[derive(Clone, Debug)]
pub struct PoolElement {
    pub template: String,
    pub terrain: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Pool {
    /// Elements, each repeated by its weight (as the game picks them).
    pub elements: Vec<Option<PoolElement>>,
    pub fallback: Option<String>,
}

/// What assembling needs to look things up.
pub trait Library {
    fn pool(&self, id: &str) -> Option<Arc<Pool>>;
    fn template(&self, id: &str) -> Option<Arc<Template>>;
    /// The ground height (first free block) at any column.
    fn height(&self, x: i32, z: i32) -> i32;
}

fn shuffle<T>(v: &mut [T], r: &mut Xoroshiro) {
    for i in (1..v.len()).rev() {
        let j = r.next_int_bound(i as i32 + 1) as usize;
        v.swap(i, j);
    }
}

/// Joins pieces from `start_pool` at (`x`, `z`) into a structure, up to
/// `depth` joins away and `max_dist` blocks from the start.
#[allow(clippy::too_many_arguments)]
/// `start_y`: where the start piece goes (None: on the ground).
#[allow(clippy::too_many_arguments)]
pub fn assemble(
    lib: &dyn Library,
    start_pool: &str,
    x: i32,
    z: i32,
    start_y: Option<i32>,
    depth: u32,
    max_dist: i32,
    start_jigsaw: Option<&str>,
    r: &mut Xoroshiro,
) -> Vec<Piece> {
    let fill = start_y.is_none();
    let Some(pool) = lib.pool(start_pool) else { return Vec::new() };
    let mut choices: Vec<PoolElement> = pool.elements.iter().flatten().cloned().collect();
    if choices.is_empty() {
        return Vec::new();
    }
    let el = choices.swap_remove(r.next_int_bound(choices.len() as i32) as usize);
    let Some(tpl) = lib.template(&el.template) else { return Vec::new() };
    let rot = r.next_int_bound(4) as u8;
    let ground = lib.height(x, z);
    // The start sits with its bottom layer one block into the ground, or
    // with the named jigsaw at the spot.
    let anchor = start_jigsaw.and_then(|n| tpl.jigsaws.iter().find(|j| j.name == n)).map(|j| rotate_pos(j.pos, rot)).unwrap_or([0, 0, 0]);
    let origin = [x - anchor[0], start_y.unwrap_or(ground - 1) - anchor[1], z - anchor[2]];
    let start = Piece { template: tpl, origin, rot, terrain: el.terrain && fill, fill };
    let limit = Bounds { min: [x - max_dist, i32::MIN / 2, z - max_dist], max: [x + max_dist, i32::MAX / 2, z + max_dist] };
    let mut pieces = vec![start];
    let mut boxes = vec![pieces[0].bounds()];
    let mut queue = std::collections::VecDeque::from([(0usize, 0u32)]);
    while let Some((pi, d)) = queue.pop_front() {
        if d >= depth || pieces.len() > 300 {
            continue;
        }
        let parent = pieces[pi].clone();
        let mut jigsaws = parent.template.jigsaws.clone();
        shuffle(&mut jigsaws, r);
        jigsaws.sort_by(|a, b| b.priority.cmp(&a.priority));
        for j in jigsaws {
            let front = j.front.rotate(parent.rot);
            let jw = parent.world(j.pos);
            let jy = if parent.terrain { lib.height(jw[0], jw[2]) - 1 + j.pos[1] } else { jw[1] };
            let target_pos = [jw[0] + front.offset()[0], jy + front.offset()[1], jw[2] + front.offset()[2]];
            let Some(pool) = lib.pool(&j.pool) else { continue };
            let mut options: Vec<Option<PoolElement>> = pool.elements.clone();
            shuffle(&mut options, r);
            if let Some(fb) = pool.fallback.as_ref().and_then(|f| lib.pool(f)) {
                let mut more = fb.elements.clone();
                shuffle(&mut more, r);
                options.extend(more);
            }
            let mut tried = std::collections::HashSet::new();
            'options: for opt in options {
                let Some(el) = opt else { break };
                if !tried.insert(el.template.clone()) {
                    continue;
                }
                let Some(tpl) = lib.template(&el.template) else { continue };
                let mut rots = [0u8, 1, 2, 3];
                shuffle(&mut rots, r);
                for rot in rots {
                    for k in &tpl.jigsaws {
                        if k.name != j.target || k.front.rotate(rot) != front.opposite() {
                            continue;
                        }
                        if matches!(front, Face::Up | Face::Down) && !j.rollable && k.top.rotate(rot) != j.top.rotate(parent.rot) {
                            continue;
                        }
                        let kr = rotate_pos(k.pos, rot);
                        let mut origin = [target_pos[0] - kr[0], target_pos[1] - kr[1], target_pos[2] - kr[2]];
                        if el.terrain {
                            origin[1] = lib.height(target_pos[0], target_pos[2]) - 1;
                        }
                        let piece = Piece { template: tpl.clone(), origin, rot, terrain: el.terrain && fill, fill };
                        let b = piece.bounds();
                        if !b.inside_xz(&limit) {
                            continue;
                        }
                        if boxes.iter().enumerate().any(|(i, o)| i != pi && o.intersects(&b)) {
                            continue;
                        }
                        // Not sticking into its parent either (beyond the
                        // touching face).
                        let mut inner = b;
                        for (a, off) in front.offset().iter().enumerate() {
                            if *off > 0 {
                                inner.min[a] += 1;
                            } else if *off < 0 {
                                inner.max[a] -= 1;
                            }
                        }
                        if boxes[pi].intersects(&inner) && !parent.terrain {
                            continue;
                        }
                        boxes.push(b);
                        pieces.push(piece);
                        queue.push_back((pieces.len() - 1, d + 1));
                        break 'options;
                    }
                }
            }
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn spread_lands_inside_its_cell() {
        for (cx, cz) in [(0, 0), (100, -40), (-7, 3)] {
            let (x, z) = spread_chunk(12345, cx, cz, 34, 8, 10_387_312, false);
            assert_eq!((x.div_euclid(34), z.div_euclid(34)), (cx.div_euclid(34), cz.div_euclid(34)));
            assert!(x.rem_euclid(34) < 26 && z.rem_euclid(34) < 26);
        }
        assert_eq!(spread_chunk(1, 5, 5, 34, 8, 10_387_312, false), spread_chunk(1, 20, 20, 34, 8, 10_387_312, false));
    }

    #[test]
    fn rotation_turns_positions_and_states() {
        assert_eq!(rotate_pos([1, 0, 0], 1), [0, 0, 1]);
        assert_eq!(Face::North.rotate(1), Face::East);
        let stairs = state_of("oak_stairs", &[("facing", "north")]).unwrap();
        let turned = rotate_state(stairs, 1);
        assert!(state_props(turned as u32).contains(&("facing", "east")));
        let log = state_of("oak_log", &[("axis", "x")]).unwrap();
        assert!(state_props(rotate_state(log, 1) as u32).contains(&("axis", "z")));
        let fence = state_of("oak_fence", &[("north", "true")]).unwrap();
        let f2 = rotate_state(fence, 1);
        assert!(state_props(f2 as u32).contains(&("east", "true")) && state_props(f2 as u32).contains(&("north", "false")));
        assert_eq!(parse_state_string("minecraft:oak_log[axis=x]"), log);
    }

    struct Lib {
        pools: HashMap<String, Arc<Pool>>,
        templates: HashMap<String, Arc<Template>>,
    }

    impl Library for Lib {
        fn pool(&self, id: &str) -> Option<Arc<Pool>> {
            self.pools.get(id).cloned()
        }
        fn template(&self, id: &str) -> Option<Arc<Template>> {
            self.templates.get(id).cloned()
        }
        fn height(&self, _x: i32, _z: i32) -> i32 {
            64
        }
    }

    #[test]
    fn jigsaw_joins_a_street_and_a_house() {
        let j = |pos: [i32; 3], front: Face, name: &str, target: &str, pool: &str| Jigsaw {
            pos,
            front,
            top: Face::Up,
            name: name.into(),
            target: target.into(),
            pool: pool.into(),
            rollable: true,
            priority: 0,
        };
        // A 5-long street with a door socket on its east side.
        let street = Template { size: [5, 1, 3], blocks: vec![([0, 0, 0], 1)], jigsaws: vec![j([4, 0, 1], Face::East, "street", "house", "houses")], loot: Vec::new() };
        // A house whose jigsaw faces west.
        let house = Template { size: [4, 4, 4], blocks: vec![([0, 0, 0], 1)], jigsaws: vec![j([0, 0, 2], Face::West, "house", "", "")], loot: Vec::new() };
        let mut pools = HashMap::new();
        pools.insert("start".into(), Arc::new(Pool { elements: vec![Some(PoolElement { template: "street".into(), terrain: false })], fallback: None }));
        pools.insert("houses".into(), Arc::new(Pool { elements: vec![Some(PoolElement { template: "house".into(), terrain: false })], fallback: None }));
        let mut templates = HashMap::new();
        templates.insert("street".into(), Arc::new(street));
        templates.insert("house".into(), Arc::new(house));
        let lib = Lib { pools, templates };
        let mut r = Xoroshiro::from_seed(3);
        let pieces = assemble(&lib, "start", 0, 0, None, 3, 80, None, &mut r);
        assert_eq!(pieces.len(), 2, "street and house");
        // The house's jigsaw sits right next to the street's.
        let sj = pieces[0].world([4, 0, 1]);
        let hj = pieces[1].world([0, 0, 2]);
        let d = (sj[0] - hj[0]).abs() + (sj[1] - hj[1]).abs() + (sj[2] - hj[2]).abs();
        assert_eq!(d, 1);
        assert!(!pieces[0].bounds().intersects(&pieces[1].bounds()));
    }
}
