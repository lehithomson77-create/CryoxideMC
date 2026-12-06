//! World generation from the game's own settings.

/// Which dimension a world part belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Dim {
    #[default]
    Overworld,
    Nether,
    End,
}

impl Dim {
    /// The game's own name for it.
    pub fn id(self) -> &'static str {
        match self {
            Dim::Overworld => "overworld",
            Dim::Nether => "the_nether",
            Dim::End => "the_end",
        }
    }

    pub fn from_id(s: &str) -> Dim {
        match s.trim_start_matches("minecraft:") {
            "the_nether" | "nether" => Dim::Nether,
            "the_end" | "end" => Dim::End,
            _ => Dim::Overworld,
        }
    }

    /// Its world settings file (noise_settings/<this>.json).
    pub fn settings(self) -> &'static str {
        match self {
            Dim::Overworld => "overworld",
            Dim::Nether => "nether",
            Dim::End => "end",
        }
    }
}

pub mod builtin;
pub mod carver;
pub mod chunk;
pub mod climate;
pub mod density;
pub mod features;
pub mod noise;
pub mod rand;
pub mod structure;
pub mod surface;
