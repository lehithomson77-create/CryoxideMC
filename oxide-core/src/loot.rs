//! Chest loot from the game's own loot tables
//! (`data/minecraft/loot_table/`): pools of weighted items, rolled when a
//! structure's chest is first opened.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

use crate::proto::items::ItemStack;
use crate::world::gen::rand::Xoroshiro;

static TABLES: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();

fn tables() -> &'static Mutex<HashMap<String, Value>> {
    TABLES.get_or_init(|| {
        let mut out = HashMap::new();
        if let Some(data) = crate::assets::read_jar() {
            if let Ok(archive) = crate::assets::Archive::new(data) {
                for name in archive.names_under("data/minecraft/loot_table/chests/") {
                    if let Some(v) = archive.read(&name).and_then(|d| serde_json::from_slice::<Value>(&d).ok()) {
                        let key = name.trim_start_matches("data/minecraft/loot_table/").trim_end_matches(".json").to_string();
                        out.insert(key, v);
                    }
                }
            }
        }
        Mutex::new(out)
    })
}

fn number(v: Option<&Value>, r: &mut Xoroshiro, default: f64) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(default),
        Some(o) => {
            if let Some(n) = o.get("value").and_then(|n| n.as_f64()) {
                return n;
            }
            let lo = o.get("min").and_then(|n| n.as_f64()).unwrap_or(default);
            let hi = o.get("max").and_then(|n| n.as_f64()).unwrap_or(lo);
            match o.get("type").and_then(|t| t.as_str()).map(|t| t.trim_start_matches("minecraft:")) {
                Some("binomial") => {
                    let n = o.get("n").and_then(|n| n.as_f64()).unwrap_or(0.0) as i32;
                    let p = o.get("p").and_then(|n| n.as_f64()).unwrap_or(0.5) as f32;
                    (0..n).filter(|_| r.next_float() < p).count() as f64
                }
                _ => lo + r.next_double() * (hi - lo),
            }
        }
        None => default,
    }
}

/// The stacks a table gives, worked out from its pools.
pub fn roll_table(table: &Value, r: &mut Xoroshiro) -> Vec<ItemStack> {
    let mut out = Vec::new();
    for pool in table.get("pools").and_then(|p| p.as_array()).cloned().unwrap_or_default() {
        let rolls = number(pool.get("rolls"), r, 1.0).round().max(0.0) as i32;
        let entries: Vec<Value> = pool.get("entries").and_then(|e| e.as_array()).cloned().unwrap_or_default();
        let weight = |e: &Value| e.get("weight").and_then(|w| w.as_i64()).unwrap_or(1).max(0) as i32;
        let total: i32 = entries.iter().map(weight).sum();
        if total <= 0 {
            continue;
        }
        for _ in 0..rolls.min(64) {
            let mut pick = r.next_int_bound(total);
            let Some(e) = entries.iter().find(|e| {
                pick -= weight(e);
                pick < 0
            }) else {
                continue;
            };
            let kind = e.get("type").and_then(|t| t.as_str()).unwrap_or("").trim_start_matches("minecraft:");
            if kind != "item" {
                continue;
            }
            let name = e.get("name").and_then(|n| n.as_str()).unwrap_or("").trim_start_matches("minecraft:");
            let Some(item) = crate::proto::registries::ITEMS.iter().position(|i| *i == name) else { continue };
            let mut count = 1.0;
            for f in e.get("functions").and_then(|f| f.as_array()).cloned().unwrap_or_default() {
                if f.get("function").and_then(|n| n.as_str()).map(|n| n.trim_start_matches("minecraft:")) == Some("set_count") {
                    count = number(f.get("count"), r, 1.0);
                }
            }
            let count = (count.floor() as i32).clamp(0, 64);
            if count > 0 {
                out.push(crate::survival::stack(item as u16, count.min(crate::survival::max_stack(name))));
            }
        }
    }
    out
}

/// Fills `slots` from a table (e.g. "chests/desert_pyramid"), scattered as
/// the game does. False if the table isn't known.
pub fn fill(table: &str, slots: &mut [Option<ItemStack>], seed: u64) -> bool {
    // An end ship's chest: its treasure, and the elytra.
    let ship = table == "oxidemc/end_ship";
    let real = if ship { "chests/end_city_treasure" } else { table };
    let Some(t) = tables().lock().ok().and_then(|m| m.get(real).cloned()) else { return false };
    let mut r = Xoroshiro::from_seed(seed);
    let mut items = roll_table(&t, &mut r);
    if ship {
        if let Some(e) = crate::proto::registries::ITEMS.iter().position(|i| *i == "elytra") {
            items.insert(0, crate::survival::stack(e as u16, 1));
        }
    }
    let mut free: Vec<usize> = (0..slots.len()).filter(|i| slots[*i].is_none()).collect();
    for s in items {
        if free.is_empty() {
            break;
        }
        let i = free.swap_remove(r.next_int_bound(free.len() as i32) as usize);
        slots[i] = Some(s);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_a_table() {
        let t: Value = serde_json::from_str(
            r#"{"pools":[{"rolls":{"type":"minecraft:uniform","min":2,"max":2},"entries":[
                {"type":"minecraft:item","name":"minecraft:bone","weight":1,
                 "functions":[{"function":"minecraft:set_count","count":3}]},
                {"type":"minecraft:empty","weight":0}]}]}"#,
        )
        .unwrap();
        let mut r = Xoroshiro::from_seed(1);
        let got = roll_table(&t, &mut r);
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|s| s.count == 3 && s.item_name() == "bone"));
    }
}
