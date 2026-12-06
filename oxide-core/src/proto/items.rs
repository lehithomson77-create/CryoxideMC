//! Item stacks on the wire: an item id, a count, and a patch of "data
//! components" (damage, a custom name, enchantments, …) over the item's
//! defaults. We read the parts we show and step over the rest; a component
//! whose layout we don't know stops the read (the packet's other slots are
//! then left as they were).

use super::nbt;
use super::registries::{COMPONENTS, ITEMS};
use super::wire::{packet, write_varint, Reader, WireError, WireResult};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ItemStack {
    pub item: u16,
    pub count: i32,
    pub damage: i32,
    pub max_damage: i32,
    pub name: Option<String>,
    pub enchanted: bool,
    /// Banners: their pattern layers (pattern, dye colour), bottom first.
    pub patterns: Vec<(String, String)>,
}

impl ItemStack {
    pub fn item_name(&self) -> &'static str {
        ITEMS.get(self.item as usize).copied().unwrap_or("air")
    }
}

/// How a component is laid out on the wire.
#[derive(Clone, Copy)]
enum Shape {
    Unit,
    Bool,
    VarInt,
    Int,
    Long,
    Float,
    Double,
    Str,
    Nbt,
    List(&'static Shape),
    Map(&'static Shape, &'static Shape),
    Struct(&'static [Shape]),
    Optional(&'static Shape),
    Either(&'static Shape, &'static Shape),
    /// A registry id, or (0) the value written out inline.
    Holder(&'static Shape),
    /// A tag name (0), or n-1 registry ids.
    HolderSet,
    /// An item id, a count, then a patch.
    Template,
    Unknown,
}

use Shape::*;

/// The layout of each component, by name (26.3).
fn shape(name: &str) -> Shape {
    const TEXT: Shape = Nbt;
    const SOUND: Shape = Holder(&Struct(&[Str, Optional(&Float)]));
    match name {
        "custom_data" | "intangible_projectile" | "map_decorations" | "debug_stick_state" | "recipes" | "lock"
        | "container_loot" | "bucket_entity_data" => Nbt,
        "max_stack_size" | "max_damage" | "damage" | "repair_cost" | "enchantable" | "additional_trade_cost" | "map_id"
        | "ominous_bottle_amplifier" | "rarity" | "dye" | "map_post_processing" | "base_color" | "damage_type"
        | "block_transformer" | "villager_food" | "provides_pottery_pattern" => VarInt,
        n if n.contains('/') && n != "painting/variant" => VarInt,
        "cushion/color" => VarInt,
        "unbreakable" | "creative_slot_lock" | "glider" | "waxed" => Unit,
        "use_effects" => Struct(&[Bool, Bool, Float]),
        "custom_name" | "item_name" => TEXT,
        "minimum_attack_charge" | "potion_duration_scale" => Float,
        "item_model" | "tooltip_style" | "note_block_sound" => Str,
        "lore" => List(&TEXT),
        "enchantments" | "stored_enchantments" => Map(&VarInt, &VarInt),
        "attribute_modifiers" => List(&Struct(&[
            VarInt,
            Struct(&[Str, Double, VarInt]),
            VarInt,
            // Display: 0 default, 1 hidden, 2 override text.
            Unknown,
        ])),
        "custom_model_data" => Struct(&[List(&Float), List(&Bool), List(&Str), List(&Int)]),
        "tooltip_display" => Struct(&[Bool, List(&VarInt)]),
        "enchantment_glint_override" => Bool,
        "food" => Struct(&[VarInt, Float, Bool]),
        "use_remainder" | "sulfur_cube_content" => Template,
        "use_cooldown" => Struct(&[Float, Optional(&Str)]),
        "damage_resistant" | "repairable" | "provides_banner_patterns" => HolderSet,
        "weapon" => Struct(&[VarInt, Float]),
        "attack_range" => Struct(&[Float, Float, Float, Float, Float, Float]),
        "piercing_weapon" => Struct(&[Bool, Bool, Optional(&SOUND), Optional(&SOUND)]),
        "dyed_color" | "map_color" => Int,
        "charged_projectiles" | "bundle_contents" => List(&Template),
        "suspicious_stew_effects" => List(&Struct(&[VarInt, VarInt])),
        "writable_book_content" => List(&Struct(&[Str, Optional(&Str)])),
        "written_book_content" => Struct(&[
            Struct(&[Str, Optional(&Str)]),
            Str,
            VarInt,
            List(&Struct(&[TEXT, Optional(&TEXT)])),
            Bool,
        ]),
        "instrument" => Holder(&Struct(&[SOUND, Float, Float, VarInt, TEXT])),
        "lodestone_tracker" => Struct(&[Optional(&Struct(&[Str, Long])), Bool]),
        "pot_decorations" => Struct(&[Optional(&Template), Optional(&Template), Optional(&Template), Optional(&Template)]),
        "container" => List(&Optional(&Template)),
        "block_state" => Map(&Str, &Str),
        "break_sound" => SOUND,
        "compostable" => Either(&Int, &Str),
        "cooking_fuel" | "brewing_fuel" => Struct(&[Either(&Int, &Str), Either(&Float, &Str)]),
        "mob_visibility" => Struct(&[HolderSet, Float]),
        "painting/variant" => Holder(&Struct(&[VarInt, VarInt, Str, Optional(&TEXT), Optional(&TEXT)])),
        _ => Unknown,
    }
}

fn skip(r: &mut Reader, s: &Shape, depth: u32) -> WireResult<()> {
    if depth > 16 {
        return Err(WireError("item data nested too deep".into()));
    }
    let count = |r: &mut Reader| -> WireResult<usize> {
        let n = r.varint()?;
        if n < 0 || n as usize > r.remaining() {
            return Err(WireError("bad list length".into()));
        }
        Ok(n as usize)
    };
    match *s {
        Unit => {}
        Bool => {
            r.bool()?;
        }
        VarInt => {
            r.varint()?;
        }
        Int | Float => {
            r.bytes(4)?;
        }
        Long | Double => {
            r.bytes(8)?;
        }
        Str => {
            r.string(32767)?;
        }
        Nbt => {
            nbt::read_network(r)?;
        }
        List(inner) => {
            for _ in 0..count(r)? {
                skip(r, inner, depth + 1)?;
            }
        }
        Map(k, v) => {
            for _ in 0..count(r)? {
                skip(r, k, depth + 1)?;
                skip(r, v, depth + 1)?;
            }
        }
        Struct(fields) => {
            for f in fields {
                skip(r, f, depth + 1)?;
            }
        }
        Optional(inner) => {
            if r.bool()? {
                skip(r, inner, depth + 1)?;
            }
        }
        Either(a, b) => {
            let inner = if r.bool()? { a } else { b };
            skip(r, inner, depth + 1)?;
        }
        Holder(inline) => {
            if r.varint()? == 0 {
                skip(r, inline, depth + 1)?;
            }
        }
        HolderSet => {
            let n = r.varint()?;
            if n == 0 {
                r.string(32767)?;
            } else {
                for _ in 0..n - 1 {
                    r.varint()?;
                }
            }
        }
        Template => {
            r.varint()?;
            r.varint()?;
            read_patch(r, &mut ItemStack::default(), depth + 1)?;
        }
        Unknown => return Err(WireError("item data we can't read yet".into())),
    }
    Ok(())
}

fn read_patch(r: &mut Reader, stack: &mut ItemStack, depth: u32) -> WireResult<()> {
    let added = r.varint()?;
    let removed = r.varint()?;
    if added < 0 || removed < 0 || added as usize > r.remaining() {
        return Err(WireError("bad item patch".into()));
    }
    for _ in 0..added {
        let id = r.varint()?;
        let name = COMPONENTS.get(id as usize).copied().ok_or_else(|| WireError("unknown item component".into()))?;
        match name {
            "damage" => stack.damage = r.varint()?,
            "max_damage" => stack.max_damage = r.varint()?,
            "custom_name" | "item_name" if depth == 0 => {
                let tag = nbt::read_network(r)?;
                if name == "custom_name" || stack.name.is_none() {
                    stack.name = Some(nbt::component_text(&tag));
                }
            }
            "enchantments" if depth == 0 => {
                let n = r.varint()?;
                stack.enchanted |= n > 0;
                for _ in 0..n.max(0) {
                    r.varint()?;
                    r.varint()?;
                }
            }
            "enchantment_glint_override" => stack.enchanted = r.bool()?,
            other => skip(r, &shape(other), depth)?,
        }
    }
    for _ in 0..removed {
        r.varint()?;
    }
    Ok(())
}

/// One slot: `None` when empty.
pub fn read_slot(r: &mut Reader) -> WireResult<Option<ItemStack>> {
    let count = r.varint()?;
    if count <= 0 {
        return Ok(None);
    }
    let item = r.varint()?;
    if item < 0 || item as usize >= ITEMS.len() {
        return Err(WireError("unknown item".into()));
    }
    let mut stack = ItemStack { item: item as u16, count, max_damage: default_max_damage(item as u16), ..Default::default() };
    read_patch(r, &mut stack, 0)?;
    Ok(Some(stack))
}

/// The usual durability of tools and armour, for the bar under the icon
/// (servers only send `max_damage` when it differs from the default).
fn default_max_damage(item: u16) -> i32 {
    let n = ITEMS.get(item as usize).copied().unwrap_or("");
    let tier = |n: &str| -> i32 {
        let prefixes = [("wooden_", 59), ("golden_", 32), ("stone_", 131), ("copper_", 190), ("iron_", 250), ("diamond_", 1561), ("netherite_", 2031)];
        prefixes.iter().find(|(p, _)| n.starts_with(p)).map(|(_, d)| *d).unwrap_or(0)
    };
    let tool = ["_pickaxe", "_axe", "_shovel", "_hoe", "_sword", "_spear"].iter().any(|s| n.ends_with(s));
    if tool {
        return tier(n);
    }
    let armour = [("_helmet", 11), ("_chestplate", 16), ("_leggings", 15), ("_boots", 13)];
    for (suffix, base) in armour {
        if let Some(material) = n.strip_suffix(suffix) {
            let m = match material {
                "leather" => 5,
                "golden" => 7,
                "chainmail" | "iron" | "copper" => 15,
                "diamond" => 33,
                "netherite" => 37,
                "turtle" => 25,
                _ => 0,
            };
            return base * m;
        }
    }
    match n {
        "bow" => 384,
        "crossbow" => 465,
        "trident" => 250,
        "shears" => 238,
        "flint_and_steel" => 64,
        "fishing_rod" => 64,
        "shield" => 336,
        "elytra" => 432,
        "mace" => 500,
        "brush" => 64,
        _ => 0,
    }
}

/// A slot as the server expects it back in `container_click`: the item and
/// count, with component hashes. We send no components; the server checks
/// and corrects us with fresh contents if we're out of step.
fn write_hashed(b: &mut Vec<u8>, stack: Option<&ItemStack>) {
    match stack {
        None => b.push(0),
        Some(s) => {
            b.push(1);
            write_varint(b, s.item as i32);
            write_varint(b, s.count);
            write_varint(b, 0);
            write_varint(b, 0);
        }
    }
}

/// `container_click`: `mode` 0 click (button 0 left, 1 right), 1 shift
/// click, 2 number key (button = hotbar slot), 4 drop (button 0 one, 1 all),
/// 6 double click. Slot -999 is outside the window.
pub fn container_click(id: i32, window: i32, state: i32, slot: i16, button: i8, mode: i32, carried: Option<&ItemStack>) -> Vec<u8> {
    let mut b = packet(id);
    write_varint(&mut b, window);
    write_varint(&mut b, state);
    b.extend(slot.to_be_bytes());
    b.push(button as u8);
    write_varint(&mut b, mode);
    write_varint(&mut b, 0);
    write_hashed(&mut b, carried);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id_of(component: &str) -> i32 {
        COMPONENTS.iter().position(|c| *c == component).unwrap() as i32
    }

    #[test]
    fn reads_plain_and_patched_stacks() {
        let stone = ITEMS.iter().position(|i| *i == "stone").unwrap() as i32;
        let mut b = Vec::new();
        write_varint(&mut b, 64);
        write_varint(&mut b, stone);
        write_varint(&mut b, 0);
        write_varint(&mut b, 0);
        let s = read_slot(&mut Reader::new(&b)).unwrap().unwrap();
        assert_eq!((s.item_name(), s.count), ("stone", 64));

        let pick = ITEMS.iter().position(|i| *i == "diamond_pickaxe").unwrap() as i32;
        let mut b = Vec::new();
        write_varint(&mut b, 1);
        write_varint(&mut b, pick);
        write_varint(&mut b, 3);
        write_varint(&mut b, 1);
        write_varint(&mut b, id_of("damage"));
        write_varint(&mut b, 100);
        write_varint(&mut b, id_of("repair_cost"));
        write_varint(&mut b, 3);
        write_varint(&mut b, id_of("enchantments"));
        write_varint(&mut b, 1);
        write_varint(&mut b, 5);
        write_varint(&mut b, 3);
        write_varint(&mut b, id_of("rarity"));
        b.push(0xAA); // a trailing byte: must be left unread
        let mut r = Reader::new(&b);
        let s = read_slot(&mut r).unwrap().unwrap();
        assert_eq!((s.damage, s.max_damage, s.enchanted), (100, 1561, true));
        assert_eq!(r.remaining(), 1);

        let mut b = vec![0];
        assert_eq!(read_slot(&mut Reader::new(&b)).unwrap(), None);
        b.clear();
        write_varint(&mut b, 1);
        write_varint(&mut b, pick);
        write_varint(&mut b, 1);
        write_varint(&mut b, 0);
        write_varint(&mut b, id_of("tool"));
        assert!(read_slot(&mut Reader::new(&b)).is_err());
    }

    #[test]
    fn click_layout() {
        let p = container_click(0x12, 0, 5, 36, 0, 0, None);
        assert_eq!(p, vec![0x12, 0, 5, 0, 36, 0, 0, 0, 0]);
    }
}
