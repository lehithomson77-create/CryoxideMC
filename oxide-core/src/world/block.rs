//! What each block state is, for drawing and collision.

use std::sync::OnceLock;

use super::blocks::{BLOCKS, STATE_COUNT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Air,
    /// A full, opaque cube.
    Solid,
    /// A full cube you can see through (glass).
    Clear,
    Leaves,
    Water,
    Lava,
    /// A slab; which half depends on the state.
    Slab,
    /// Not drawn and not solid yet (plants, torches, rails, doors...).
    Hidden,
    /// Invisible but solid.
    Barrier,
}

pub struct Block {
    pub name: &'static str,
    pub first: u32,
    /// The state a freshly placed block has.
    pub default: u32,
    /// Each property's name and values, in the game's order.
    pub props: &'static [(&'static str, &'static [&'static str])],
    pub kind: Kind,
    pub top: [u8; 3],
    pub side: [u8; 3],
    /// Seconds-ish of breaking time (the game's destroy time); -1 can't break.
    pub hardness: f32,
    /// Needs the right tool to drop anything (breaks slower by hand).
    pub needs_tool: bool,
}

/// A block state's shape, after looking at its properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Shape {
    Air,
    Cube,
    Clear,
    Leaves,
    Water,
    Lava,
    SlabBottom,
    SlabTop,
    Hidden,
    Barrier,
}

impl Shape {
    /// Hides the faces of neighbours behind it.
    pub fn is_opaque_cube(self) -> bool {
        matches!(self, Shape::Cube | Shape::Leaves)
    }

    /// Blocks movement.
    pub fn collision(self) -> Option<(f64, f64)> {
        match self {
            Shape::Cube | Shape::Clear | Shape::Leaves | Shape::Barrier => Some((0.0, 1.0)),
            Shape::SlabBottom => Some((0.0, 0.5)),
            Shape::SlabTop => Some((0.5, 1.0)),
            _ => None,
        }
    }

    pub fn is_liquid(self) -> bool {
        matches!(self, Shape::Water | Shape::Lava)
    }
}

/// The index into `BLOCKS` of the block a state belongs to.
pub fn block_index(state: u32) -> usize {
    match BLOCKS.binary_search_by(|b| b.first.cmp(&state)) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    }
}

pub fn block_of(state: u32) -> &'static Block {
    &BLOCKS[block_index(state)]
}

/// The value index of property `prop` for `state` (the last property
/// changes fastest).
pub fn prop_value(state: u32, block: &Block, prop: usize) -> usize {
    let mut offset = state.saturating_sub(block.first) as usize;
    for (i, (_, values)) in block.props.iter().enumerate().rev() {
        let count = values.len().max(1);
        if i == prop {
            return offset % count;
        }
        offset /= count;
    }
    0
}

/// Every property of a state as (name, value).
pub fn state_props(state: u32) -> Vec<(&'static str, &'static str)> {
    let b = block_of(state);
    (0..b.props.len())
        .map(|i| {
            let (name, values) = b.props[i];
            (name, values.get(prop_value(state, b, i)).copied().unwrap_or(""))
        })
        .collect()
}

fn shape_for(state: u32) -> Shape {
    let b = block_of(state);
    match b.kind {
        Kind::Air => Shape::Air,
        Kind::Solid => Shape::Cube,
        Kind::Clear => Shape::Clear,
        Kind::Leaves => Shape::Leaves,
        Kind::Water => Shape::Water,
        Kind::Lava => Shape::Lava,
        Kind::Hidden => Shape::Hidden,
        Kind::Barrier => Shape::Barrier,
        // Slab "type" is the first property: top, bottom, double.
        Kind::Slab => match prop_value(state, b, 0) {
            0 => Shape::SlabTop,
            1 => Shape::SlabBottom,
            _ => Shape::Cube,
        },
    }
}

struct Tables {
    shapes: Vec<Shape>,
    blocks: Vec<u16>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let n = STATE_COUNT as usize;
        let mut shapes = Vec::with_capacity(n);
        let mut blocks = Vec::with_capacity(n);
        for s in 0..STATE_COUNT {
            shapes.push(shape_for(s));
            blocks.push(block_index(s) as u16);
        }
        Tables { shapes, blocks }
    })
}

/// A state's shape. States the table doesn't know are drawn as stone-grey cubes.
pub fn shape(state: u16) -> Shape {
    tables().shapes.get(state as usize).copied().unwrap_or(Shape::Cube)
}

pub fn colours(state: u16) -> ([u8; 3], [u8; 3]) {
    match tables().blocks.get(state as usize) {
        Some(&i) => {
            let b = &BLOCKS[i as usize];
            (b.top, b.side)
        }
        None => ([150, 150, 150], [150, 150, 150]),
    }
}

/// A block's state id by name with some properties changed from its
/// default, e.g. `("oak_log", &[("axis", "x")])`.
pub fn state_of(name: &str, changes: &[(&str, &str)]) -> Option<u16> {
    let (i, b) = BLOCKS.iter().enumerate().find(|(_, b)| b.name == name)?;
    if changes.is_empty() {
        return Some(b.default as u16);
    }
    let end = BLOCKS.get(i + 1).map(|n| n.first).unwrap_or(super::blocks::STATE_COUNT as u32);
    let want: Vec<(&str, &str)> = state_props(b.default)
        .into_iter()
        .map(|(k, v)| (k, changes.iter().find(|(ck, _)| *ck == k).map(|(_, cv)| *cv).unwrap_or(v)))
        .collect();
    (b.first..end).find(|&s| state_props(s) == want).map(|s| s as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(name: &str) -> u32 {
        BLOCKS.iter().find(|b| b.name == name).unwrap().first
    }

    #[test]
    fn known_states() {
        assert_eq!(shape(0), Shape::Air);
        assert_eq!(shape(1), Shape::Cube); // stone
        assert_eq!(block_of(9).name, "grass_block");
        assert_eq!(shape(first("water") as u16), Shape::Water);
        assert_eq!(shape(first("short_grass") as u16), Shape::Hidden);
    }

    #[test]
    fn slab_halves() {
        // oak_slab: type (top, bottom, double) x waterlogged (true, false).
        let f = first("oak_slab");
        assert_eq!(shape(f as u16), Shape::SlabTop);
        assert_eq!(shape((f + 1) as u16), Shape::SlabTop);
        assert_eq!(shape((f + 2) as u16), Shape::SlabBottom);
        assert_eq!(shape((f + 3) as u16), Shape::SlabBottom);
        assert_eq!(shape((f + 4) as u16), Shape::Cube);
    }

    #[test]
    fn states_by_name() {
        assert_eq!(state_of("stone", &[]), Some(1));
        let x = state_of("oak_log", &[("axis", "x")]).unwrap();
        let y = state_of("oak_log", &[]).unwrap();
        assert_ne!(x, y);
        assert!(state_props(y as u32).contains(&("axis", "y")));
        assert!(state_props(x as u32).contains(&("axis", "x")));
    }

    #[test]
    fn props_by_name() {
        let f = first("oak_slab");
        assert_eq!(state_props(f + 3), vec![("type", "bottom"), ("waterlogged", "false")]);
        assert_eq!(state_props(9), vec![("snowy", "false")]);
        assert!(block_of(1).hardness > 1.0 && block_of(1).needs_tool);
    }

    #[test]
    fn every_state_has_a_block() {
        assert_eq!(block_of(STATE_COUNT - 1).name, BLOCKS.last().unwrap().name);
        assert_eq!(tables().shapes.len(), STATE_COUNT as usize);
    }
}
