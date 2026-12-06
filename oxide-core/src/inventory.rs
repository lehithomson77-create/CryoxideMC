//! The player's inventory and any open container (chest, furnace, crafting
//! table, …), kept in step with the server, and shown by the app.
//!
//! Window 0 is the player's own inventory, laid out as the game does:
//! 0 crafting result, 1–4 crafting grid, 5–8 armour (head to feet), 9–35
//! the main inventory, 36–44 the hotbar, 45 the off hand. Any other window
//! lists its own slots first, then the player's 27 main and 9 hotbar slots.

use serde::Serialize;

use crate::proto::items::{read_slot, ItemStack};
use crate::proto::nbt;
use crate::proto::registries::MENUS;
use crate::proto::wire::{Reader, WireResult};

pub const PLAYER_SLOTS: usize = 46;

#[derive(Clone, Debug)]
pub struct Window {
    pub id: i32,
    pub menu: String,
    pub title: String,
    pub slots: Vec<Option<ItemStack>>,
    pub state: i32,
    /// Furnace numbers: fuel left, fuel total, cooking done, cooking total.
    pub data: [i32; 4],
    /// Looms: the patterns on offer, and the one picked.
    pub options: Vec<String>,
    pub chosen: Option<String>,
}

impl Window {
    pub fn new(id: i32, menu: &str, title: &str, own: usize) -> Window {
        Window { id, menu: menu.into(), title: title.into(), slots: vec![None; own + 36], state: 0, data: [0; 4], options: Vec::new(), chosen: None }
    }
}

#[derive(Debug)]
pub struct Inventory {
    pub player: Vec<Option<ItemStack>>,
    pub player_state: i32,
    pub open: Option<Window>,
    pub carried: Option<ItemStack>,
}

impl Default for Inventory {
    fn default() -> Self {
        Inventory { player: vec![None; PLAYER_SLOTS], player_state: 0, open: None, carried: None }
    }
}

/// One slot as the app sees it.
#[derive(Serialize, Debug, Clone)]
pub struct SlotView {
    pub id: u16,
    pub item: String,
    pub count: i32,
    /// Durability left, 0..1, or -1 for items that don't wear out.
    pub durability: f32,
    pub name: Option<String>,
    pub glint: bool,
}

fn view(s: &Option<ItemStack>) -> Option<SlotView> {
    let s = s.as_ref()?;
    Some(SlotView {
        id: s.item,
        item: s.item_name().to_string(),
        count: s.count,
        durability: if s.max_damage > 0 && s.damage > 0 {
            (1.0 - s.damage as f32 / s.max_damage as f32).clamp(0.0, 1.0)
        } else {
            -1.0
        },
        name: s.name.clone(),
        glint: s.enchanted,
    })
}

/// Everything the inventory screen and hotbar need.
#[derive(Serialize, Debug)]
pub struct InventoryView {
    pub window: i32,
    pub menu: String,
    pub title: String,
    pub slots: Vec<Option<SlotView>>,
    pub carried: Option<SlotView>,
    pub hotbar: Vec<Option<SlotView>>,
    /// Armour points worn (0–20), for the armour bar.
    pub armor: i32,
    /// Furnaces: how far the item has cooked and how much fuel is left
    /// (0..1), or -1 for other windows.
    pub progress: f32,
    pub fuel: f32,
    /// Looms: patterns to pick from (id, name), and the one picked.
    pub options: Vec<(String, String)>,
    pub chosen: Option<String>,
}

impl Inventory {
    pub fn view(&self) -> InventoryView {
        let (window, menu, title, slots) = match &self.open {
            Some(w) => (w.id, w.menu.clone(), w.title.clone(), w.slots.iter().map(view).collect()),
            None => (0, "player".into(), "Inventory".into(), self.player.iter().map(view).collect()),
        };
        InventoryView {
            window,
            menu,
            title,
            slots,
            carried: view(&self.carried),
            hotbar: self.player[36..45].iter().map(view).collect(),
            armor: self.player[5..9].iter().flatten().map(|s| crate::survival::armour(s.item_name()).0).sum::<i32>().min(20),
            progress: self.furnace(2, 3),
            fuel: self.furnace(0, 1),
            options: self.open.as_ref().map(|w| w.options.iter().map(|o| (o.clone(), crate::world::banner::pretty(o))).collect()).unwrap_or_default(),
            chosen: self.open.as_ref().and_then(|w| w.chosen.clone()),
        }
    }

    fn furnace(&self, a: usize, b: usize) -> f32 {
        match &self.open {
            Some(w) if matches!(w.menu.as_str(), "furnace" | "blast_furnace" | "smoker") => {
                if w.data[b] > 0 {
                    (w.data[a] as f32 / w.data[b] as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
            _ => -1.0,
        }
    }

    /// The window and its state id for a click.
    pub fn click_target(&self) -> (i32, i32) {
        match &self.open {
            Some(w) => (w.id, w.state),
            None => (0, self.player_state),
        }
    }

    /// An open container mirrors the player's inventory in its last 36
    /// slots: copy them back so the hotbar stays right.
    pub fn mirror_from_open(&mut self) {
        if let Some(w) = &self.open {
            let n = w.slots.len();
            if n >= 36 {
                for i in 0..36 {
                    self.player[9 + i] = w.slots[n - 36 + i].clone();
                }
            }
        }
    }

    fn set_window_slot(&mut self, window: i32, slot: i16, item: Option<ItemStack>) {
        if window == 0 {
            if let Some(s) = self.player.get_mut(slot as usize) {
                *s = item;
            }
            return;
        }
        if let Some(w) = self.open.as_mut().filter(|w| w.id == window) {
            if let Some(s) = w.slots.get_mut(slot as usize) {
                *s = item;
            }
            self.mirror_from_open();
        }
    }

    /// `container_set_content`.
    pub fn read_content(&mut self, r: &mut Reader) -> WireResult<()> {
        let window = r.varint()?;
        let state = r.varint()?;
        let n = r.varint()?.clamp(0, 256) as usize;
        let mut slots = Vec::with_capacity(n);
        let mut complete = true;
        for _ in 0..n {
            match read_slot(r) {
                Ok(s) => slots.push(s),
                Err(_) => {
                    complete = false;
                    break;
                }
            }
        }
        let carried = if complete { read_slot(r).ok().flatten() } else { self.carried.clone() };
        if window == 0 {
            self.player_state = state;
            for (i, s) in slots.into_iter().enumerate().take(PLAYER_SLOTS) {
                self.player[i] = s;
            }
        } else if let Some(w) = self.open.as_mut().filter(|w| w.id == window) {
            w.state = state;
            if w.slots.len() < n {
                w.slots.resize(n, None);
            }
            for (i, s) in slots.into_iter().enumerate() {
                w.slots[i] = s;
            }
            self.mirror_from_open();
        }
        if complete {
            self.carried = carried;
        }
        Ok(())
    }

    /// `container_set_slot`.
    pub fn read_slot_update(&mut self, r: &mut Reader) -> WireResult<()> {
        let window = r.varint()?;
        let state = r.varint()?;
        let slot = r.i16()?;
        let item = read_slot(r)?;
        if window == 0 {
            self.player_state = state;
        } else if let Some(w) = self.open.as_mut().filter(|w| w.id == window) {
            w.state = state;
        }
        self.set_window_slot(window, slot, item);
        Ok(())
    }

    /// `set_cursor_item`: what's held on the cursor.
    pub fn read_cursor(&mut self, r: &mut Reader) -> WireResult<()> {
        self.carried = read_slot(r)?;
        Ok(())
    }

    /// `set_player_inventory`: one slot by the inventory's own numbering
    /// (0–8 hotbar, 9–35 main, 36–39 feet to head, 40 off hand).
    pub fn read_player_slot(&mut self, r: &mut Reader) -> WireResult<()> {
        let index = r.varint()?;
        let item = read_slot(r)?;
        let slot = match index {
            0..=8 => 36 + index,
            9..=35 => index,
            36..=39 => 8 - (index - 36),
            40 => 45,
            _ => return Ok(()),
        };
        self.player[slot as usize] = item.clone();
        // Keep an open container's copy in step too.
        if let Some(w) = self.open.as_mut() {
            let n = w.slots.len();
            if (9..45).contains(&slot) && n >= 36 {
                w.slots[n - 36 + (slot as usize - 9)] = item;
            }
        }
        Ok(())
    }

    /// `open_screen`.
    pub fn read_open(&mut self, r: &mut Reader) -> WireResult<()> {
        let id = r.varint()?;
        let menu = r.varint()?;
        let title = nbt::read_network(r).map(|t| nbt::component_text(&t)).unwrap_or_default();
        let menu = MENUS.get(menu as usize).copied().unwrap_or("generic_9x3").to_string();
        let own = own_slots(&menu);
        self.open = Some(Window { id, menu, title, slots: vec![None; own + 36], state: 0, data: [0; 4], options: Vec::new(), chosen: None });
        self.mirror_to_open();
        Ok(())
    }

    pub fn mirror_to_open(&mut self) {
        if let Some(w) = self.open.as_mut() {
            let n = w.slots.len();
            for i in 0..36 {
                w.slots[n - 36 + i] = self.player[9 + i].clone();
            }
        }
    }

    /// `container_set_data`: a furnace's fuel and cooking numbers.
    pub fn read_data(&mut self, r: &mut Reader) -> WireResult<()> {
        let window = r.varint()?;
        let property = r.i16()?;
        let value = r.i16()?;
        if let Some(w) = self.open.as_mut().filter(|w| w.id == window) {
            if let Some(d) = w.data.get_mut(property as usize) {
                *d = value as i32;
            }
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.open = None;
        self.carried = None;
    }
}

/// How many slots a menu has of its own, before the player's 36.
pub fn own_slots(menu: &str) -> usize {
    match menu {
        "generic_9x1" => 9,
        "generic_9x2" => 18,
        "generic_9x3" | "shulker_box" => 27,
        "generic_9x4" => 36,
        "generic_9x5" => 45,
        "generic_9x6" => 54,
        "generic_3x3" | "crafter_3x3" => 9,
        "crafting" => 10,
        "furnace" | "blast_furnace" | "smoker" => 3,
        "anvil" | "smithing" | "grindstone" | "merchant" => 3,
        "cartography_table" => 3,
        "loom" => 4,
        "stonecutter" => 2,
        "enchantment" => 2,
        "brewing_stand" => 5,
        "hopper" => 5,
        "beacon" => 1,
        "lectern" => 1,
        _ => 27,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::wire::write_varint;

    #[test]
    fn player_slot_numbering_and_hotbar() {
        let mut inv = Inventory::default();
        let mut b = Vec::new();
        write_varint(&mut b, 2); // hotbar slot 3
        write_varint(&mut b, 5);
        write_varint(&mut b, 1); // stone
        write_varint(&mut b, 0);
        write_varint(&mut b, 0);
        inv.read_player_slot(&mut Reader::new(&b)).unwrap();
        assert_eq!(inv.player[38].as_ref().unwrap().count, 5);
        let v = inv.view();
        assert_eq!(v.hotbar[2].as_ref().unwrap().item, "stone");
        assert_eq!(v.slots.len(), PLAYER_SLOTS);
    }

    #[test]
    fn chest_mirrors_player_inventory() {
        let mut inv = Inventory::default();
        inv.player[36] = Some(ItemStack { item: 1, count: 3, ..Default::default() });
        inv.open = Some(Window { id: 4, menu: "generic_9x3".into(), title: String::new(), slots: vec![None; 63], state: 0, data: [0; 4], options: Vec::new(), chosen: None });
        inv.mirror_to_open();
        assert_eq!(inv.open.as_ref().unwrap().slots[54].as_ref().unwrap().count, 3);
        inv.set_window_slot(4, 54, None);
        assert!(inv.player[36].is_none());
        assert_eq!(inv.click_target(), (4, 0));
    }
}
