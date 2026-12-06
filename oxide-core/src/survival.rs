//! Survival facts about items: what they're worth as food, armour and fuel,
//! how long they last and how many fit in a stack. Numbers are the game's
//! published values (as documented on the Minecraft wiki).

use crate::proto::items::ItemStack;
use crate::proto::registries::ITEMS;

/// Food: (hunger points, saturation modifier). Saturation gained is
/// points × modifier × 2.
pub fn food(name: &str) -> Option<(i32, f32)> {
    Some(match name {
        "apple" | "chorus_fruit" => (4, 0.3),
        "baked_potato" | "bread" | "cooked_cod" | "cooked_rabbit" => (5, 0.6),
        "beetroot" => (1, 0.6),
        "beetroot_soup" | "mushroom_stew" | "suspicious_stew" | "cooked_chicken" => (6, 0.6),
        "carrot" => (3, 0.6),
        "cooked_mutton" | "cooked_salmon" => (6, 0.8),
        "cooked_porkchop" | "cooked_beef" => (8, 0.8),
        "cookie" => (2, 0.1),
        "dried_kelp" => (1, 0.3),
        "golden_apple" | "enchanted_golden_apple" => (4, 1.2),
        "golden_carrot" => (6, 1.2),
        "honey_bottle" => (6, 0.1),
        "melon_slice" | "poisonous_potato" => (2, 0.3),
        "potato" => (1, 0.3),
        "pufferfish" | "tropical_fish" => (1, 0.1),
        "pumpkin_pie" => (8, 0.3),
        "rabbit_stew" => (10, 0.6),
        "beef" | "porkchop" | "rabbit" => (3, 0.3),
        "chicken" | "mutton" => (2, 0.3),
        "cod" | "salmon" | "sweet_berries" | "glow_berries" => (2, 0.1),
        "rotten_flesh" => (4, 0.1),
        "spider_eye" => (2, 0.8),
        _ => return None,
    })
}

/// Food that can be eaten even when full.
pub fn always_edible(name: &str) -> bool {
    matches!(name, "golden_apple" | "enchanted_golden_apple" | "chorus_fruit" | "honey_bottle" | "suspicious_stew")
}

/// What's left after eating (the bowl, the bottle).
pub fn leftover(name: &str) -> Option<&'static str> {
    match name {
        "beetroot_soup" | "mushroom_stew" | "rabbit_stew" | "suspicious_stew" => Some("bowl"),
        "honey_bottle" => Some("glass_bottle"),
        _ => None,
    }
}

/// How long eating takes, in ticks.
pub fn eat_ticks(name: &str) -> u32 {
    if name == "dried_kelp" {
        16
    } else {
        32
    }
}

/// The armour slot (player window: 5 head, 6 chest, 7 legs, 8 feet).
pub fn armour_slot(name: &str) -> Option<usize> {
    if name.ends_with("_helmet") || name == "carved_pumpkin" || name.ends_with("_head") || name.ends_with("_skull") {
        Some(5)
    } else if name.ends_with("_chestplate") || name == "elytra" {
        Some(6)
    } else if name.ends_with("_leggings") {
        Some(7)
    } else if name.ends_with("_boots") {
        Some(8)
    } else {
        None
    }
}

fn piece(name: &str) -> Option<usize> {
    ["_helmet", "_chestplate", "_leggings", "_boots"].iter().position(|s| name.ends_with(s))
}

/// Armour points and toughness of one piece.
pub fn armour(name: &str) -> (i32, f32) {
    let Some(p) = piece(name) else { return (0, 0.0) };
    let (points, tough): ([i32; 4], f32) = match name.split('_').next().unwrap_or("") {
        "leather" => ([1, 3, 2, 1], 0.0),
        "golden" => ([2, 5, 3, 1], 0.0),
        "chainmail" => ([2, 5, 4, 1], 0.0),
        "copper" => ([2, 4, 3, 1], 0.0),
        "iron" => ([2, 6, 5, 2], 0.0),
        "diamond" => ([3, 8, 6, 3], 2.0),
        "netherite" => ([3, 8, 6, 3], 3.0),
        "turtle" => ([2, 0, 0, 0], 0.0),
        _ => ([0; 4], 0.0),
    };
    (points[p], tough)
}

/// Damage left after armour (the game's armour formula).
pub fn after_armour(damage: f32, points: i32, toughness: f32) -> f32 {
    let p = points as f32;
    let effective = (p - damage / (2.0 + toughness / 4.0)).max(p / 5.0).min(20.0);
    damage * (1.0 - effective / 25.0)
}

/// How many uses an item has (0: it doesn't wear out).
pub fn max_damage(name: &str) -> i32 {
    if let Some(p) = piece(name) {
        let base = [11, 16, 15, 13][p];
        let m = match name.split('_').next().unwrap_or("") {
            "leather" => 5,
            "golden" => 7,
            "chainmail" | "iron" => 15,
            "copper" => 11,
            "diamond" => 33,
            "netherite" => 37,
            "turtle" => 25,
            _ => 0,
        };
        return base * m;
    }
    let tool = ["_pickaxe", "_axe", "_shovel", "_hoe", "_sword", "_spear"].iter().any(|s| name.ends_with(s));
    if tool {
        return match name.split('_').next().unwrap_or("") {
            "wooden" => 59,
            "stone" => 131,
            "copper" => 190,
            "iron" => 250,
            "golden" => 32,
            "diamond" => 1561,
            "netherite" => 2031,
            _ => 0,
        };
    }
    match name {
        "shears" => 238,
        "flint_and_steel" | "fishing_rod" => 64,
        "bow" => 384,
        "crossbow" => 465,
        "shield" => 336,
        "trident" => 250,
        "mace" => 500,
        "elytra" => 432,
        "brush" => 64,
        _ => 0,
    }
}

/// How many fit in one slot.
pub fn max_stack(name: &str) -> i32 {
    if max_damage(name) > 0 {
        return 1;
    }
    let one = ["_bed", "_boat", "_raft", "_minecart", "_bucket", "_stew", "_soup", "_music_disc", "_shulker_box", "_banner_pattern"];
    if one.iter().any(|s| name.ends_with(s)) || name.starts_with("music_disc") || name.contains("potion") {
        return 1;
    }
    match name {
        "minecart" | "saddle" | "cake" | "totem_of_undying" | "written_book" | "enchanted_book" | "writable_book" | "shulker_box"
        | "milk_bucket" | "water_bucket" | "lava_bucket" | "powder_snow_bucket" | "knowledge_book" | "debug_stick" => 1,
        "ender_pearl" | "snowball" | "egg" | "brown_egg" | "blue_egg" | "bucket" | "honey_bottle" | "armor_stand" | "wind_charge" => 16,
        n if n.ends_with("_sign") || n.ends_with("_banner") => 16,
        _ => 64,
    }
}

/// A stack of an item, set up to wear out if it does.
pub fn stack(item: u16, count: i32) -> ItemStack {
    let name = ITEMS.get(item as usize).copied().unwrap_or("air");
    ItemStack { item, count, max_damage: max_damage(name), ..Default::default() }
}

/// How long an item burns in a furnace (ticks), 0 if it doesn't.
pub fn fuel(name: &str) -> i32 {
    match name {
        "lava_bucket" => 20000,
        "coal_block" => 16000,
        "dried_kelp_block" => 4001,
        "blaze_rod" => 2400,
        "coal" | "charcoal" => 1600,
        "bamboo" | "scaffolding" => 50,
        "stick" | "bowl" | "dead_bush" | "azalea" => 100,
        "crafting_table" | "bookshelf" | "chest" | "trapped_chest" | "barrel" | "lectern" | "jukebox" | "note_block" | "composter"
        | "daylight_detector" | "loom" | "cartography_table" | "fletching_table" | "smithing_table" | "chiseled_bookshelf" => 300,
        "bow" | "crossbow" | "fishing_rod" | "ladder" => 300,
        n if n.ends_with("_log") || n.ends_with("_wood") || n.ends_with("_planks") || n.ends_with("_stem") || n.ends_with("_hyphae") => {
            if n.starts_with("crimson") || n.starts_with("warped") {
                0
            } else {
                300
            }
        }
        n if n.ends_with("_slab") && is_wood(n) => 150,
        n if (n.ends_with("_stairs") || n.ends_with("_fence") || n.ends_with("_fence_gate") || n.ends_with("_trapdoor") || n.ends_with("_pressure_plate"))
            && is_wood(n) =>
        {
            300
        }
        n if (n.ends_with("_door") || n.ends_with("_sign") || n.ends_with("_boat")) && is_wood(n) => 200,
        n if n.ends_with("_button") && is_wood(n) => 100,
        n if n.starts_with("wooden_") => 200,
        n if n.ends_with("_sapling") || n.ends_with("_wool") || n.ends_with("_carpet") => {
            if n.ends_with("_carpet") {
                67
            } else {
                100
            }
        }
        _ => 0,
    }
}

fn is_wood(n: &str) -> bool {
    ["oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "bamboo", "pale_oak"].iter().any(|w| n.starts_with(w))
}

/// Death messages, by what last hurt the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    Fall,
    Void,
    Starve,
    Mob(&'static str),
    Explosion,
    Lava,
    Fire,
    Drown,
    Generic,
}

impl Cause {
    pub fn message(&self, name: &str) -> String {
        match self {
            Cause::Fall => format!("{name} fell from a high place"),
            Cause::Void => format!("{name} fell out of the world"),
            Cause::Starve => format!("{name} starved to death"),
            Cause::Explosion => format!("{name} was blown up by Creeper"),
            Cause::Lava => format!("{name} tried to swim in lava"),
            Cause::Fire => format!("{name} went up in flames"),
            Cause::Drown => format!("{name} drowned"),
            Cause::Mob(kind) => {
                let mut c = kind.chars();
                let pretty = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
                if *kind == "skeleton" {
                    format!("{name} was shot by Skeleton")
                } else {
                    format!("{name} was slain by {pretty}")
                }
            }
            Cause::Generic => format!("{name} died"),
        }
    }

    /// Armour does nothing against these.
    pub fn ignores_armour(&self) -> bool {
        matches!(self, Cause::Fall | Cause::Void | Cause::Starve | Cause::Drown)
    }
}

/// Hunger, as the game keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hunger {
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub timer: u32,
}

impl Default for Hunger {
    fn default() -> Self {
        Hunger { food: 20, saturation: 5.0, exhaustion: 0.0, timer: 0 }
    }
}

/// What a hunger tick wants done to health.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HungerTick {
    Nothing,
    Heal(f32),
    Starve,
}

impl Hunger {
    pub fn exhaust(&mut self, amount: f32) {
        self.exhaustion = (self.exhaustion + amount).min(40.0);
    }

    pub fn eat(&mut self, points: i32, modifier: f32) {
        self.food = (self.food + points).min(20);
        self.saturation = (self.saturation + points as f32 * modifier * 2.0).min(self.food as f32);
    }

    /// One tick (normal difficulty).
    pub fn tick(&mut self, health: f32) -> HungerTick {
        if self.exhaustion > 4.0 {
            self.exhaustion -= 4.0;
            if self.saturation > 0.0 {
                self.saturation = (self.saturation - 1.0).max(0.0);
            } else {
                self.food = (self.food - 1).max(0);
            }
        }
        let hurt = health < 20.0;
        if self.saturation > 0.0 && hurt && self.food >= 20 {
            self.timer += 1;
            if self.timer >= 10 {
                let heal = self.saturation.min(6.0);
                self.exhaust(heal);
                self.timer = 0;
                return HungerTick::Heal(heal / 6.0);
            }
        } else if self.food >= 18 && hurt {
            self.timer += 1;
            if self.timer >= 80 {
                self.exhaust(6.0);
                self.timer = 0;
                return HungerTick::Heal(1.0);
            }
        } else if self.food <= 0 {
            self.timer += 1;
            if self.timer >= 80 {
                self.timer = 0;
                if health > 1.0 {
                    return HungerTick::Starve;
                }
            }
        } else {
            self.timer = 0;
        }
        HungerTick::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_facts() {
        assert_eq!(food("bread"), Some((5, 0.6)));
        assert_eq!(armour_slot("iron_helmet"), Some(5));
        assert_eq!(armour_slot("diamond_boots"), Some(8));
        assert_eq!(armour("diamond_chestplate"), (8, 2.0));
        assert_eq!(max_damage("iron_chestplate"), 240);
        assert_eq!(max_damage("diamond_pickaxe"), 1561);
        assert_eq!(max_stack("iron_sword"), 1);
        assert_eq!(max_stack("ender_pearl"), 16);
        assert_eq!(max_stack("oak_sign"), 16);
        assert_eq!(max_stack("dirt"), 64);
        assert_eq!(max_stack("water_bucket"), 1);
        assert_eq!(max_stack("bucket"), 16);
        assert_eq!(fuel("coal"), 1600);
        assert_eq!(fuel("oak_planks"), 300);
        assert_eq!(fuel("crimson_planks"), 0);
        assert_eq!(fuel("stone"), 0);
        // Full diamond (20 points, toughness 8) takes 10 damage down to 3.
        assert!((after_armour(10.0, 20, 8.0) - 3.0).abs() < 1e-4);
        assert_eq!(after_armour(10.0, 0, 0.0), 10.0);
    }

    #[test]
    fn hunger_drains_and_heals() {
        let mut h = Hunger::default();
        h.exhaust(4.5);
        h.tick(20.0);
        assert_eq!((h.food, h.saturation), (20, 4.0));
        h.saturation = 0.0;
        h.exhaust(4.5);
        h.tick(20.0);
        assert_eq!(h.food, 19);
        // Food 19, hurt: heals once every 80 ticks.
        let mut heals = 0;
        for _ in 0..160 {
            if let HungerTick::Heal(_) = h.tick(10.0) {
                heals += 1;
            }
        }
        assert_eq!(heals, 2);
        let mut s = Hunger { food: 0, saturation: 0.0, exhaustion: 0.0, timer: 0 };
        assert!((0..80).any(|_| s.tick(5.0) == HungerTick::Starve));
        let mut e = Hunger { food: 10, saturation: 0.0, ..Default::default() };
        e.eat(5, 0.6);
        assert_eq!(e.food, 15);
        assert!((e.saturation - 6.0).abs() < 1e-4);
        assert_eq!(Cause::Mob("zombie").message("Steve"), "Steve was slain by Zombie");
    }
}
