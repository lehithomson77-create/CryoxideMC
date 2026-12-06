//! Crafting recipes, read from the game's own files (`data/minecraft/
//! recipe`), for singleplayer: shaped and shapeless crafting-table recipes,
//! with item tags (any planks, any logs…) worked out.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::proto::registries::ITEMS;

#[derive(Clone, Debug)]
pub enum Recipe {
    Shaped { w: usize, h: usize, cells: Vec<Option<Vec<u16>>>, result: (u16, i32) },
    Shapeless { ingredients: Vec<Vec<u16>>, result: (u16, i32) },
    /// Furnace (0), blast furnace (1) or smoker (2): one item in, one out.
    Cooking { kind: u8, input: Vec<u16>, result: (u16, i32), time: i32 },
}

static RECIPES: Mutex<Option<Arc<Vec<Recipe>>>> = Mutex::new(None);

pub fn set(recipes: Vec<Recipe>) {
    if let Ok(mut r) = RECIPES.lock() {
        *r = Some(Arc::new(recipes));
    }
}

fn item_id(name: &str) -> Option<u16> {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    ITEMS.iter().position(|i| *i == n).map(|i| i as u16)
}

/// Reads every crafting recipe. `read` gives a file from the game's jar.
pub fn load(read: &dyn Fn(&str) -> Option<Vec<u8>>, names: &[String]) -> Vec<Recipe> {
    let mut tags: HashMap<String, Vec<u16>> = HashMap::new();
    let tag = |name: &str, tags: &mut HashMap<String, Vec<u16>>| -> Vec<u16> {
        fn resolve(name: &str, read: &dyn Fn(&str) -> Option<Vec<u8>>, depth: u32, cache: &mut HashMap<String, Vec<u16>>) -> Vec<u16> {
            let key = name.strip_prefix("minecraft:").unwrap_or(name).to_string();
            if let Some(v) = cache.get(&key) {
                return v.clone();
            }
            let mut out = Vec::new();
            if depth < 6 {
                if let Some(v) = read(&format!("data/minecraft/tags/item/{key}.json")).and_then(|d| serde_json::from_slice::<Value>(&d).ok()) {
                    for e in v.get("values").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                        let id = match &e {
                            Value::String(s) => s.clone(),
                            o => o.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        };
                        if let Some(t) = id.strip_prefix('#') {
                            out.extend(resolve(t, read, depth + 1, cache));
                        } else if let Some(i) = item_id(&id) {
                            out.push(i);
                        }
                    }
                }
            }
            cache.insert(key, out.clone());
            out
        }
        resolve(name, read, 0, tags)
    };
    let ingredient = |v: &Value, tags: &mut HashMap<String, Vec<u16>>| -> Option<Vec<u16>> {
        let mut out = Vec::new();
        let mut one = |s: &str, tags: &mut HashMap<String, Vec<u16>>| {
            if let Some(t) = s.strip_prefix('#') {
                out.extend(tag(t, tags));
            } else if let Some(i) = item_id(s) {
                out.push(i);
            }
        };
        match v {
            Value::String(s) => one(s, tags),
            Value::Array(a) => {
                for x in a {
                    if let Some(s) = x.as_str() {
                        one(s, tags);
                    } else if let Some(s) = x.get("item").and_then(|i| i.as_str()) {
                        one(s, tags);
                    } else if let Some(s) = x.get("tag").and_then(|i| i.as_str()) {
                        one(&format!("#{s}"), tags);
                    }
                }
            }
            o => {
                if let Some(s) = o.get("item").and_then(|i| i.as_str()) {
                    one(s, tags);
                } else if let Some(s) = o.get("tag").and_then(|i| i.as_str()) {
                    one(&format!("#{s}"), tags);
                }
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    };
    let mut recipes = Vec::new();
    for name in names {
        let Some(v) = read(name).and_then(|d| serde_json::from_slice::<Value>(&d).ok()) else { continue };
        let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let result = v.get("result").and_then(|r| {
            let id = r.get("id").or_else(|| r.get("item")).and_then(|i| i.as_str()).or_else(|| r.as_str())?;
            Some((item_id(id)?, r.get("count").and_then(|c| c.as_i64()).unwrap_or(1) as i32))
        });
        let Some(result) = result else { continue };
        match kind {
            "minecraft:crafting_shaped" => {
                let pattern: Vec<String> =
                    v.get("pattern").and_then(|p| p.as_array()).map(|a| a.iter().filter_map(|r| r.as_str().map(String::from)).collect()).unwrap_or_default();
                let h = pattern.len();
                let w = pattern.iter().map(|r| r.chars().count()).max().unwrap_or(0);
                if w == 0 || h == 0 || w > 3 || h > 3 {
                    continue;
                }
                let mut keys: HashMap<char, Vec<u16>> = HashMap::new();
                if let Some(Value::Object(k)) = v.get("key") {
                    for (c, val) in k {
                        if let (Some(ch), Some(ing)) = (c.chars().next(), ingredient(val, &mut tags)) {
                            keys.insert(ch, ing);
                        }
                    }
                }
                let mut cells = Vec::with_capacity(w * h);
                let mut ok = true;
                for row in &pattern {
                    let chars: Vec<char> = row.chars().collect();
                    for x in 0..w {
                        let c = chars.get(x).copied().unwrap_or(' ');
                        if c == ' ' {
                            cells.push(None);
                        } else if let Some(i) = keys.get(&c) {
                            cells.push(Some(i.clone()));
                        } else {
                            ok = false;
                        }
                    }
                }
                if ok {
                    recipes.push(Recipe::Shaped { w, h, cells, result });
                }
            }
            "minecraft:crafting_shapeless" => {
                let list = v.get("ingredients").and_then(|i| i.as_array()).cloned().unwrap_or_default();
                let ingredients: Option<Vec<Vec<u16>>> = list.iter().map(|x| ingredient(x, &mut tags)).collect();
                if let Some(ingredients) = ingredients.filter(|i| !i.is_empty() && i.len() <= 9) {
                    recipes.push(Recipe::Shapeless { ingredients, result });
                }
            }
            "minecraft:smelting" | "minecraft:blasting" | "minecraft:smoking" => {
                let kind = match kind {
                    "minecraft:smelting" => 0,
                    "minecraft:blasting" => 1,
                    _ => 2,
                };
                let default_time = if kind == 0 { 200 } else { 100 };
                let time = v.get("cookingtime").and_then(|t| t.as_i64()).unwrap_or(default_time) as i32;
                if let Some(input) = v.get("ingredient").and_then(|i| ingredient(i, &mut tags)) {
                    recipes.push(Recipe::Cooking { kind, input, result, time: time.max(1) });
                }
            }
            _ => {}
        }
    }
    recipes
}

/// What cooking an item gives in a furnace (`kind` 0), blast furnace (1)
/// or smoker (2): the result and how long it takes.
pub fn cook(kind: u8, item: u16) -> Option<((u16, i32), i32)> {
    let recipes = RECIPES.lock().ok()?.clone()?;
    cooked(&recipes, kind, item)
}

pub fn cooked(recipes: &[Recipe], kind: u8, item: u16) -> Option<((u16, i32), i32)> {
    recipes.iter().find_map(|r| match r {
        Recipe::Cooking { kind: k, input, result, time } if *k == kind && input.contains(&item) => Some((*result, *time)),
        _ => None,
    })
}

/// What a crafting grid (`size` × `size`, item ids) makes, if anything.
pub fn craft(grid: &[Option<u16>], size: usize) -> Option<(u16, i32)> {
    let recipes = RECIPES.lock().ok()?.clone()?;
    matches(&recipes, grid, size)
}

pub fn matches(recipes: &[Recipe], grid: &[Option<u16>], size: usize) -> Option<(u16, i32)> {
    let filled: Vec<(usize, usize, u16)> =
        (0..size * size).filter_map(|i| grid.get(i).copied().flatten().map(|it| (i % size, i / size, it))).collect();
    if filled.is_empty() {
        return None;
    }
    let (x0, y0) = (filled.iter().map(|f| f.0).min()?, filled.iter().map(|f| f.1).min()?);
    let (x1, y1) = (filled.iter().map(|f| f.0).max()?, filled.iter().map(|f| f.1).max()?);
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let at = |x: usize, y: usize| grid.get((y0 + y) * size + x0 + x).copied().flatten();
    for r in recipes {
        match r {
            Recipe::Shaped { w: rw, h: rh, cells, result } => {
                if (*rw, *rh) != (w, h) {
                    continue;
                }
                for mirror in [false, true] {
                    let ok = (0..h).all(|y| {
                        (0..w).all(|x| {
                            let cx = if mirror { w - 1 - x } else { x };
                            match (&cells[y * w + cx], at(x, y)) {
                                (None, None) => true,
                                (Some(opts), Some(it)) => opts.contains(&it),
                                _ => false,
                            }
                        })
                    });
                    if ok {
                        return Some(*result);
                    }
                }
            }
            Recipe::Cooking { .. } => {}
            Recipe::Shapeless { ingredients, result } => {
                if ingredients.len() != filled.len() {
                    continue;
                }
                let mut left: Vec<u16> = filled.iter().map(|f| f.2).collect();
                let ok = ingredients.iter().all(|opts| match left.iter().position(|it| opts.contains(it)) {
                    Some(i) => {
                        left.swap_remove(i);
                        true
                    }
                    None => false,
                });
                if ok {
                    return Some(*result);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: &str) -> u16 {
        item_id(n).unwrap()
    }

    #[test]
    fn reads_and_matches_recipes() {
        let files: HashMap<&str, &str> = [
            ("data/minecraft/recipe/stick.json", r##"{"type":"minecraft:crafting_shaped","pattern":["#","#"],"key":{"#":"#minecraft:planks"},"result":{"id":"minecraft:stick","count":4}}"##),
            ("data/minecraft/recipe/oak_planks.json", r##"{"type":"minecraft:crafting_shapeless","ingredients":["#minecraft:oak_logs"],"result":{"id":"minecraft:oak_planks","count":4}}"##),
            ("data/minecraft/recipe/iron_ingot_from_smelting_raw_iron.json", r##"{"type":"minecraft:smelting","ingredient":"minecraft:raw_iron","result":{"id":"minecraft:iron_ingot"},"cookingtime":200}"##),
            ("data/minecraft/tags/item/planks.json", r##"{"values":["minecraft:oak_planks","minecraft:spruce_planks"]}"##),
            ("data/minecraft/tags/item/oak_logs.json", r##"{"values":["minecraft:oak_log","minecraft:oak_wood"]}"##),
        ]
        .into_iter()
        .collect();
        let read = |n: &str| files.get(n).map(|s| s.as_bytes().to_vec());
        let names: Vec<String> = files.keys().filter(|k| k.contains("/recipe/")).map(|s| s.to_string()).collect();
        let recipes = load(&read, &names);
        assert_eq!(recipes.len(), 3);
        assert_eq!(cooked(&recipes, 0, id("raw_iron")), Some(((id("iron_ingot"), 1), 200)));
        assert_eq!(cooked(&recipes, 1, id("raw_iron")), None);
        // Two planks stacked in the right column of a 2×2 grid: 4 sticks.
        let grid = [None, Some(id("spruce_planks")), None, Some(id("oak_planks"))];
        assert_eq!(matches(&recipes, &grid, 2), Some((id("stick"), 4)));
        let grid = [None, None, None, None, Some(id("oak_log")), None, None, None, None];
        assert_eq!(matches(&recipes, &grid, 3), Some((id("oak_planks"), 4)));
        let grid = [Some(id("oak_log")), Some(id("oak_log")), None, None];
        assert_eq!(matches(&recipes, &grid, 2), None);
    }
}
