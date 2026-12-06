//! Skins: other players' skins (downloaded from the address the server
//! gives in the player list, drawn on their model), and changing the
//! signed-in player's own skin.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::world::mobs::{def, unwrap, FaceTex, MobModel};

/// How many players' skins can be shown at once (atlas space is kept for
/// them); the least recently seen gives way.
pub const MAX_SKINS: u16 = 16;

enum State {
    Loading,
    Failed,
    /// The model, the atlas slot group it uses, and the model set it was
    /// made for (a new set means new, blank slots).
    Ready(Arc<MobModel>, usize, usize),
}

#[derive(Default)]
struct Skins {
    by_uuid: HashMap<u128, State>,
    /// Which player uses each group of slots, oldest first.
    groups: Vec<u128>,
}

static SKINS: Mutex<Option<Skins>> = Mutex::new(None);

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).user_agent("OxideMC").build()
}

/// A player's own model, if their skin is ready. Starts fetching it the
/// first time (when the server gave its address).
pub fn model(uuid: u128, textures: Option<&str>) -> Option<Arc<MobModel>> {
    let set = crate::assets::current_models()?;
    let set_id = Arc::as_ptr(&set) as usize;
    let mut guard = SKINS.lock().ok()?;
    let skins = guard.get_or_insert_with(Skins::default);
    match skins.by_uuid.get(&uuid) {
        Some(State::Ready(m, _, made_for)) if *made_for == set_id => return Some(m.clone()),
        Some(State::Loading) | Some(State::Failed) => return None,
        _ => {}
    }
    let textures = textures?.to_string();
    skins.by_uuid.insert(uuid, State::Loading);
    std::thread::spawn(move || {
        let made = fetch(&textures).and_then(|(png, slim)| install(uuid, &png, slim));
        if let Ok(mut g) = SKINS.lock() {
            let skins = g.get_or_insert_with(Skins::default);
            match made {
                Some((m, group, set_id)) => {
                    skins.by_uuid.insert(uuid, State::Ready(m, group, set_id));
                }
                None => {
                    skins.by_uuid.insert(uuid, State::Failed);
                }
            }
        }
    });
    None
}

/// The skin picture and whether it has slim arms.
fn fetch(textures: &str) -> Option<(Vec<u8>, bool)> {
    let json: Value = serde_json::from_slice(&decode_base64(textures)?).ok()?;
    let skin = json.get("textures")?.get("SKIN")?;
    let url = skin.get("url")?.as_str()?;
    let slim = skin.get("metadata").and_then(|m| m.get("model")).and_then(|m| m.as_str()) == Some("slim");
    if !url.starts_with("http://textures.minecraft.net/") && !url.starts_with("https://textures.minecraft.net/") {
        return None;
    }
    let url = url.replacen("http://", "https://", 1);
    let mut data = Vec::new();
    agent().get(&url).call().ok()?.into_reader().take(1 << 20).read_to_end(&mut data).ok()?;
    Some((data, slim))
}

/// The player model, cut from a skin picture.
pub fn player_model(img: &crate::assets::Image, slim: bool, slot: &mut dyn FnMut(usize) -> u16, tiles: &mut Vec<(u16, [u8; 1024])>) -> Option<MobModel> {
    let mut d = def("player")?;
    // Old 64×32 skins have no left limbs of their own: they reuse the right.
    if img.height * 2 <= img.width {
        if let Some(p) = d.parts.get_mut(4) {
            p.tex = (40, 16);
        }
        if let Some(p) = d.parts.get_mut(6) {
            p.tex = (0, 16);
        }
    }
    // Slim arms are 3 pixels wide.
    if slim {
        if let Some(p) = d.parts.get_mut(3) {
            p.size[0] = 3.0;
            p.origin[0] = -2.0;
        }
        if let Some(p) = d.parts.get_mut(4) {
            p.size[0] = 3.0;
        }
    }
    let mut parts = Vec::new();
    for (j, part) in d.parts.iter().enumerate() {
        let mut faces: [FaceTex; 6] = Default::default();
        for (f, (x, y, w, h)) in unwrap(part).into_iter().enumerate() {
            if w == 0 || h == 0 {
                continue;
            }
            let s = slot(j * 6 + f);
            let (tile, u, v) = crate::assets::cut(img, x, y, w, h);
            tiles.push((s, tile));
            faces[f] = Some((s, u, v));
        }
        parts.push((*part, faces));
    }
    Some(MobModel { parts })
}

/// Puts a skin into the atlas and makes the player's model from it.
fn install(uuid: u128, png: &[u8], slim: bool) -> Option<(Arc<MobModel>, usize, usize)> {
    let img = crate::assets::decode_png(png).ok()?;
    if img.width < 64 || img.width % 64 != 0 || (img.height != img.width && img.height * 2 != img.width) {
        return None;
    }
    let set = crate::assets::current_models()?;
    let set_id = Arc::as_ptr(&set) as usize;
    let per = def("player")?.parts.len() * 6;
    let (base, count) = set.skin_slots;
    let groups = (count as usize / per.max(1)).min(MAX_SKINS as usize);
    if groups == 0 {
        return None;
    }
    // A group of slots: a free one, or the oldest player's.
    let group = {
        let mut guard = SKINS.lock().ok()?;
        let skins = guard.get_or_insert_with(Skins::default);
        skins.groups.retain(|u| *u != uuid);
        let used: Vec<usize> = skins
            .by_uuid
            .values()
            .filter_map(|s| match s {
                State::Ready(_, g, made) if *made == set_id => Some(*g),
                _ => None,
            })
            .collect();
        let group = match (0..groups).find(|g| !used.contains(g)) {
            Some(g) => g,
            None => {
                let oldest = skins.groups.remove(0);
                let g = match skins.by_uuid.remove(&oldest) {
                    Some(State::Ready(_, g, _)) => g,
                    _ => 0,
                };
                g
            }
        };
        skins.groups.push(uuid);
        group
    };
    let mut tiles = Vec::new();
    let start = base as usize + group * per;
    let model = player_model(&img, slim, &mut |i| (start + i) as u16, &mut tiles)?;
    crate::assets::patch_atlas(&tiles);
    Some((Arc::new(model), group, set_id))
}

pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The face (8×8 RGBA, hat on top) of a skin picture.
pub fn face(png: &[u8]) -> Option<Vec<u8>> {
    let img = crate::assets::decode_png(png).ok()?;
    let k = (img.width / 64).max(1);
    let mut out = vec![0u8; 8 * 8 * 4];
    for y in 0..8u32 {
        for x in 0..8u32 {
            let px = |ox: u32, oy: u32| {
                let i = (((oy + y) * k * img.width + (ox + x) * k) * 4) as usize;
                img.rgba.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]]).unwrap_or([0; 4])
            };
            let (f, hat) = (px(8, 8), px(40, 8));
            let c = if hat[3] > 127 { hat } else { f };
            let o = ((y * 8 + x) * 4) as usize;
            out[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Some(out)
}

const PROFILE: &str = "https://api.minecraftservices.com/minecraft/profile/skins";

fn explain(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(401, _) => "Your sign-in has expired. Sign out and back in, then try again.".into(),
        ureq::Error::Status(400, r) => {
            let body = r.into_string().unwrap_or_default();
            if body.is_empty() {
                "Minecraft didn't accept that picture.".into()
            } else {
                format!("Minecraft didn't accept that picture ({body}).")
            }
        }
        ureq::Error::Status(429, _) => "Too many changes: wait a minute and try again.".into(),
        ureq::Error::Status(code, _) => format!("Minecraft's skin service said no (error {code})."),
        ureq::Error::Transport(t) => format!("Couldn't reach Minecraft's skin service ({t})."),
    }
}

/// Sets the signed-in player's skin (a 64×64 or 64×32 PNG, base64).
pub fn upload(token: &str, png_base64: &str, slim: bool) -> Result<(), String> {
    if token.is_empty() {
        return Err("Sign in with Microsoft first.".into());
    }
    let png = decode_base64(png_base64).ok_or("That picture couldn't be read.")?;
    let img = crate::assets::decode_png(&png).map_err(|_| "Skins have to be PNG pictures.".to_string())?;
    if img.width != 64 || (img.height != 64 && img.height != 32) {
        return Err(format!("Skins are 64×64 pixels (or 64×32). That picture is {}×{}.", img.width, img.height));
    }
    let boundary = "OxideMCskinUpload7MA4YWxk";
    let mut body = Vec::new();
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{}\r\n", if slim { "slim" } else { "classic" }).as_bytes());
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
    body.extend(&png);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    agent()
        .post(PROFILE)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send_bytes(&body)
        .map(|_| ())
        .map_err(explain)
}

/// Back to the default skin.
pub fn reset(token: &str) -> Result<(), String> {
    if token.is_empty() {
        return Err("Sign in with Microsoft first.".into());
    }
    agent().delete(&format!("{PROFILE}/active")).set("Authorization", &format!("Bearer {token}")).call().map(|_| ()).map_err(explain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip() {
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert_eq!(decode_base64(&crate::social::base64(b"hello skins")).unwrap(), b"hello skins");
    }
}
