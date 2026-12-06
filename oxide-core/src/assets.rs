//! The game's own textures and block models. OxideMC ships none of
//! Mojang's art: after a Microsoft sign-in (which proves the player owns the
//! game) it downloads the official client jar from Mojang, the same file the
//! Java launcher fetches, keeps it in the app's data folder, and reads the
//! block textures, blockstates and models out of it here.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

use crate::world::block::state_props;
use crate::world::blocks::{BLOCKS, STATE_COUNT};
use crate::world::model::{self, AtlasLayout, Dir, Element, ElementRotation, FaceDef, ModelSet, Placed, Quad};
use crate::{emit, Event};

pub(crate) const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const ATLAS_COLUMNS: u32 = 64;

/// The block texture atlas: RGBA, `width` × `height`.
pub struct Atlas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static MODELS: Mutex<Option<Arc<ModelSet>>> = Mutex::new(None);
static ATLAS: Mutex<Option<Arc<Atlas>>> = Mutex::new(None);
static ITEM_ATLAS: Mutex<Option<Arc<ItemAtlas>>> = Mutex::new(None);
static ATLAS_VERSION: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn set_data_dir(path: PathBuf) {
    if let Ok(mut d) = DATA_DIR.lock() {
        *d = Some(path);
    }
}

/// The app's folder for game files and saved worlds.
pub fn data_dir() -> Option<PathBuf> {
    DATA_DIR.lock().ok()?.clone()
}

pub fn current_models() -> Option<Arc<ModelSet>> {
    MODELS.lock().ok().and_then(|m| m.clone())
}

/// Writes tiles into the atlas (players' skins) and tells the app.
pub fn patch_atlas(tiles: &[(u16, [u8; 1024])]) {
    let Ok(mut guard) = ATLAS.lock() else { return };
    let Some(old) = guard.as_ref() else { return };
    let mut atlas = Atlas { width: old.width, height: old.height, pixels: old.pixels.clone() };
    let columns = atlas.width / 16;
    for (slot, tile) in tiles {
        let (col, row) = (*slot as u32 % columns, *slot as u32 / columns);
        for y in 0..16u32 {
            let py = row * 16 + y;
            if py >= atlas.height {
                continue;
            }
            let dst = ((py * atlas.width + col * 16) * 4) as usize;
            atlas.pixels[dst..dst + 64].copy_from_slice(&tile[(y * 64) as usize..(y * 64 + 64) as usize]);
        }
    }
    *guard = Some(Arc::new(atlas));
    ATLAS_VERSION.fetch_add(1, Ordering::SeqCst);
}

/// Part of a skin-like texture (64 wide, or a multiple) as one 16×16
/// tile: the tile and the part's u, v extent in it (parts bigger than 16
/// pixels are shrunk to fit).
pub fn cut(img: &Image, x: u32, y: u32, w: u32, h: u32) -> ([u8; 1024], f32, f32) {
    let k = (img.width / 64).max(1);
    let big = w.max(h).max(16) as f32;
    let mut tile = [0u8; 1024];
    for ty in 0..16u32 {
        for tx in 0..16u32 {
            let (fx, fy) = (tx as f32 * big / 16.0, ty as f32 * big / 16.0);
            if fx >= w as f32 || fy >= h as f32 {
                continue;
            }
            let (sx, sy) = ((x + fx as u32) * k, (y + fy as u32) * k);
            if sx >= img.width || sy >= img.height {
                continue;
            }
            let si = ((sy * img.width + sx) * 4) as usize;
            let di = ((ty * 16 + tx) * 4) as usize;
            tile[di..di + 4].copy_from_slice(&img.rgba[si..si + 4]);
        }
    }
    let scale = 16.0 / big;
    (tile, w as f32 * scale, h as f32 * scale)
}

/// The atlas and a number that changes whenever it does (0: none yet).
pub fn atlas() -> (u64, Option<Arc<Atlas>>) {
    (ATLAS_VERSION.load(Ordering::SeqCst), ATLAS.lock().ok().and_then(|a| a.clone()))
}

pub fn item_atlas() -> Option<Arc<ItemAtlas>> {
    ITEM_ATLAS.lock().ok().and_then(|a| a.clone())
}

fn status(state: &str, progress: f32, message: &str) {
    emit(Event::Assets { state: state.into(), progress, message: message.into() });
}

/// The downloaded game file's bytes, if it's here.
pub fn read_jar() -> Option<Vec<u8>> {
    std::fs::read(jar_path()?).ok()
}

fn jar_path() -> Option<PathBuf> {
    let dir = DATA_DIR.lock().ok()?.clone()?;
    Some(dir.join(format!("client-{}.jar", crate::proto::ids::GAME_VERSION)))
}

/// Loads the game's files in the background, downloading them first if
/// `may_download` (only after a Microsoft sign-in) and they aren't here yet.
pub fn ensure(may_download: bool) {
    if current_models().is_some() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(move || {
        let result = load(may_download);
        BUSY.store(false, Ordering::SeqCst);
        match result {
            Ok(true) => status("ready", 1.0, "Textures ready"),
            Ok(false) => {}
            Err(e) => status("error", 0.0, &e),
        }
    });
}

fn load(may_download: bool) -> Result<bool, String> {
    let Some(path) = jar_path() else { return Ok(false) };
    let dir = path.parent().map(|p| p.to_path_buf());
    if !path.exists() {
        if !may_download {
            return Ok(false);
        }
        download(&path)?;
    }
    status("loading", 0.0, "Loading textures…");
    let data = std::fs::read(&path).map_err(|e| format!("Couldn't read the game files: {e}"))?;
    let zip = match Zip::parse(&data) {
        Ok(z) => z,
        Err(e) => {
            // A broken download: throw it away so the next sign-in fetches it again.
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
    };
    let (set, atlas, items) = build(&zip)?;
    // Crafting recipes, for singleplayer.
    let recipe_files = zip.names_under("data/minecraft/recipe/");
    crate::crafting::set(crate::crafting::load(&|n: &str| zip.read(n), &recipe_files));
    if let Ok(mut i) = ITEM_ATLAS.lock() {
        *i = Some(Arc::new(items));
    }
    let set = Arc::new(set);
    if let Ok(mut a) = ATLAS.lock() {
        *a = Some(Arc::new(atlas));
    }
    ATLAS_VERSION.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut m) = MODELS.lock() {
        *m = Some(set.clone());
    }
    if let Some(game) = crate::current_game() {
        game.set_models(Some(set));
    }
    if let Some(dir) = dir {
        crate::sound::enable(dir.join("sounds"));
    }
    Ok(true)
}

fn get_json(agent: &ureq::Agent, url: &str) -> Result<Value, String> {
    let body = agent
        .get(url)
        .call()
        .map_err(|e| format!("Couldn't reach Mojang: {e}"))?
        .into_string()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

fn download(path: &PathBuf) -> Result<(), String> {
    use sha1::{Digest, Sha1};
    status("downloading", 0.0, "Getting Minecraft's textures from Mojang…");
    let agent = ureq::AgentBuilder::new().user_agent("OxideMC").build();
    let manifest = get_json(&agent, MANIFEST)?;
    let version = crate::proto::ids::GAME_VERSION;
    let url = manifest
        .get("versions")
        .and_then(|v| v.as_array())
        .and_then(|vs| vs.iter().find(|v| v.get("id").and_then(|i| i.as_str()) == Some(version)))
        .and_then(|v| v.get("url"))
        .and_then(|u| u.as_str())
        .ok_or_else(|| format!("Mojang doesn't list version {version}"))?
        .to_string();
    let info = get_json(&agent, &url)?;
    let client = info.pointer("/downloads/client").ok_or("No client download listed")?;
    let jar_url = client.get("url").and_then(|u| u.as_str()).ok_or("No client download listed")?;
    let sha = client.get("sha1").and_then(|u| u.as_str()).unwrap_or("").to_string();
    let size = client.get("size").and_then(|s| s.as_u64()).unwrap_or(0);

    let mut reader = agent
        .get(jar_url)
        .call()
        .map_err(|e| format!("Couldn't download the game files: {e}"))?
        .into_reader();
    let mut data = Vec::with_capacity(size as usize);
    let mut buf = vec![0u8; 1 << 16];
    let mut last = -1i32;
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if size > 0 {
            let pct = (data.len() as u64 * 100 / size) as i32;
            if pct / 2 != last / 2 {
                last = pct;
                status("downloading", pct as f32 / 100.0, &format!("Downloading textures… {pct}%"));
            }
        }
    }
    if !sha.is_empty() {
        let mut h = Sha1::new();
        h.update(&data);
        let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != sha {
            return Err("The download was damaged. Try again.".into());
        }
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, &data).map_err(|e| format!("Couldn't save the game files: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------- zip

#[derive(Clone)]
struct Entry {
    method: u16,
    local: usize,
    compressed: usize,
    size: usize,
}

/// Just enough of a zip reader for a jar: the central directory, and stored
/// or deflated entries. Only the game's assets are indexed.
pub struct Zip<'a> {
    data: &'a [u8],
    entries: HashMap<String, Entry>,
}

/// A zip that owns its bytes (kept around for reading files later).
pub struct Archive {
    data: Vec<u8>,
    entries: HashMap<String, Entry>,
}

impl Archive {
    pub fn new(data: Vec<u8>) -> Result<Archive, String> {
        let entries = Zip::parse(&data)?.entries;
        Ok(Archive { data, entries })
    }

    pub fn zip(&self) -> Zip<'_> {
        Zip { data: &self.data, entries: self.entries.iter().map(|(k, e)| (k.clone(), e.clone())).collect() }
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        read_entry(&self.data, self.entries.get(name)?)
    }

    pub fn names_under(&self, prefix: &str) -> Vec<String> {
        let mut v: Vec<String> = self.entries.keys().filter(|k| k.starts_with(prefix)).cloned().collect();
        v.sort();
        v
    }
}

fn read_entry(d: &[u8], e: &Entry) -> Option<Vec<u8>> {
    if u32_at(d, e.local)? != 0x0403_4b50 {
        return None;
    }
    let start = e.local + 30 + u16_at(d, e.local + 26)? as usize + u16_at(d, e.local + 28)? as usize;
    let raw = d.get(start..start + e.compressed)?;
    match e.method {
        0 => Some(raw.to_vec()),
        8 => {
            let mut out = Vec::with_capacity(e.size);
            flate2::read::DeflateDecoder::new(raw).read_to_end(&mut out).ok()?;
            Some(out)
        }
        _ => None,
    }
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

impl<'a> Zip<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Zip<'a>, String> {
        let bad = || "The game files are damaged".to_string();
        if data.len() < 22 {
            return Err(bad());
        }
        let floor = data.len().saturating_sub(22 + 65535);
        let eocd = (floor..=data.len() - 22)
            .rev()
            .find(|&i| u32_at(data, i) == Some(0x0605_4b50))
            .ok_or_else(bad)?;
        let mut count = u16_at(data, eocd + 10).ok_or_else(bad)? as u64;
        let mut cd = u32_at(data, eocd + 16).ok_or_else(bad)? as u64;
        // Zip64: the real numbers are in a record the locator points to.
        if (count == 0xFFFF || cd == 0xFFFF_FFFF) && eocd >= 20 && u32_at(data, eocd - 20) == Some(0x0706_4b50) {
            let rec = u64_at(data, eocd - 12).ok_or_else(bad)? as usize;
            if u32_at(data, rec) == Some(0x0606_4b50) {
                count = u64_at(data, rec + 32).ok_or_else(bad)?;
                cd = u64_at(data, rec + 48).ok_or_else(bad)?;
            }
        }
        let mut entries = HashMap::new();
        let mut at = cd as usize;
        for _ in 0..count {
            if u32_at(data, at) != Some(0x0201_4b50) {
                return Err(bad());
            }
            let method = u16_at(data, at + 10).ok_or_else(bad)?;
            let compressed = u32_at(data, at + 20).ok_or_else(bad)? as usize;
            let size = u32_at(data, at + 24).ok_or_else(bad)? as usize;
            let name_len = u16_at(data, at + 28).ok_or_else(bad)? as usize;
            let extra_len = u16_at(data, at + 30).ok_or_else(bad)? as usize;
            let comment_len = u16_at(data, at + 32).ok_or_else(bad)? as usize;
            let local = u32_at(data, at + 42).ok_or_else(bad)? as usize;
            let name = data.get(at + 46..at + 46 + name_len).ok_or_else(bad)?;
            if name.starts_with(b"assets/minecraft/") || name.starts_with(b"data/minecraft/recipe/") || name.starts_with(b"data/minecraft/tags/item/")
                || name.starts_with(b"data/minecraft/tags/block/")
                || name.starts_with(b"data/minecraft/worldgen/")
                || name.starts_with(b"data/minecraft/tags/worldgen/")
                || name.starts_with(b"data/minecraft/structure/")
            {
                if let Ok(name) = std::str::from_utf8(name) {
                    entries.insert(name.to_string(), Entry { method, local, compressed, size });
                }
            }
            at += 46 + name_len + extra_len + comment_len;
        }
        Ok(Zip { data, entries })
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        read_entry(self.data, self.entries.get(name)?)
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn names_under(&self, prefix: &str) -> Vec<String> {
        let mut v: Vec<String> = self.entries.keys().filter(|k| k.starts_with(prefix)).cloned().collect();
        v.sort();
        v
    }
}

// ---------------------------------------------------------------- png

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes a PNG into RGBA (not interlaced; every colour type and depth).
pub fn decode_png(data: &[u8]) -> Result<Image, String> {
    let bad = |m: &str| format!("Bad texture: {m}");
    if data.len() < 8 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(bad("not a PNG"));
    }
    let mut at = 8;
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0u32, 0u32, 0u8, 0u8, 0u8);
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat = Vec::new();
    while at + 8 <= data.len() {
        let len = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let kind = &data[at + 4..at + 8];
        let body = data.get(at + 8..at + 8 + len).ok_or_else(|| bad("cut short"))?;
        match kind {
            b"IHDR" => {
                if body.len() < 13 {
                    return Err(bad("header"));
                }
                w = u32::from_be_bytes(body[0..4].try_into().unwrap());
                h = u32::from_be_bytes(body[4..8].try_into().unwrap());
                depth = body[8];
                ctype = body[9];
                interlace = body[12];
            }
            b"PLTE" => palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(bad("size"));
    }
    if interlace != 0 {
        return Err(bad("interlaced"));
    }
    let channels = match ctype {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(bad("colour type")),
    };
    let bits = channels * depth as usize;
    let stride = (w as usize * bits + 7) / 8;
    let bpp = ((bits + 7) / 8).max(1);
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&idat[..]).read_to_end(&mut raw).map_err(|_| bad("data"))?;
    if raw.len() < (stride + 1) * h as usize {
        return Err(bad("short data"));
    }
    // Undo the per-row filters.
    let mut px = vec![0u8; stride * h as usize];
    for y in 0..h as usize {
        let filter = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        let (done, rest) = px.split_at_mut(y * stride);
        let prev = if y > 0 { &done[(y - 1) * stride..] } else { &[][..] };
        let cur = &mut rest[..stride];
        for i in 0..stride {
            let a = if i >= bpp { cur[i - bpp] as i32 } else { 0 };
            let b = if y > 0 { prev[i] as i32 } else { 0 };
            let c = if y > 0 && i >= bpp { prev[i - bpp] as i32 } else { 0 };
            let x = src[i] as i32;
            cur[i] = match filter {
                0 => x,
                1 => x + a,
                2 => x + b,
                3 => x + (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    x + if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return Err(bad("filter")),
            } as u8;
        }
    }
    // One sample (scaled to 8 bits) of row y.
    let sample = |row: &[u8], index: usize| -> u8 {
        match depth {
            8 => row[index],
            16 => row[index * 2],
            d => {
                let d = d as usize;
                let bit = index * d;
                let v = (row[bit / 8] >> (8 - d - bit % 8)) & ((1 << d) - 1) as u8;
                if ctype == 3 {
                    v
                } else {
                    (v as u32 * 255 / ((1 << d) - 1)) as u8
                }
            }
        }
    };
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h as usize {
        let row = &px[y * stride..(y + 1) * stride];
        for x in 0..w as usize {
            let i = x * channels;
            let out = match ctype {
                0 => {
                    let g = sample(row, i);
                    [g, g, g, 255]
                }
                2 => [sample(row, i), sample(row, i + 1), sample(row, i + 2), 255],
                3 => {
                    let idx = sample(row, i) as usize;
                    let c = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    [c[0], c[1], c[2], trns.get(idx).copied().unwrap_or(255)]
                }
                4 => {
                    let g = sample(row, i);
                    [g, g, g, sample(row, i + 1)]
                }
                _ => [sample(row, i), sample(row, i + 1), sample(row, i + 2), sample(row, i + 3)],
            };
            rgba.extend_from_slice(&out);
        }
    }
    Ok(Image { width: w, height: h, rgba })
}

// ---------------------------------------------------------------- models

/// How a texture lets light through.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Alpha {
    Opaque,
    Cutout,
    Translucent,
}

struct Builder<'z> {
    zip: &'z Zip<'z>,
    tiles: Vec<[u8; 1024]>,
    tile_alpha: Vec<Alpha>,
    slots: HashMap<String, u16>,
    json: HashMap<String, Option<Value>>,
    models: HashMap<String, Option<(Arc<Vec<Element>>, Alpha)>>,
    /// Whole textures read for `region` (entity skins).
    images: HashMap<String, Option<Arc<Image>>>,
    atlas: AtlasLayout,
}

/// "minecraft:block/stone" or "block/stone" → "block/stone".
fn short(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

fn f3(v: Option<&Value>) -> Option<[f32; 3]> {
    let a = v?.as_array()?;
    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32])
}

fn value_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

impl<'z> Builder<'z> {
    fn new(zip: &'z Zip<'z>) -> Self {
        let mut b = Builder {
            zip,
            tiles: vec![[255u8; 1024]],
            tile_alpha: vec![Alpha::Opaque],
            slots: HashMap::new(),
            json: HashMap::new(),
            models: HashMap::new(),
            images: HashMap::new(),
            atlas: AtlasLayout { columns: ATLAS_COLUMNS, width: ATLAS_COLUMNS * 16, height: 16 },
        };
        // Slot 1: the "missing" checkerboard.
        let mut missing = [0u8; 1024];
        for i in 0..256 {
            let (x, y) = (i % 16, i / 16);
            let c = if (x < 8) ^ (y < 8) { [248, 0, 248, 255] } else { [0, 0, 0, 255] };
            missing[i * 4..i * 4 + 4].copy_from_slice(&c);
        }
        b.tiles.push(missing);
        b.tile_alpha.push(Alpha::Opaque);
        b
    }

    /// Reads a texture as one 16×16 tile (first frame of an animation).
    fn load_tile(&self, id: &str) -> Option<([u8; 1024], Alpha)> {
        let img = self.zip.read(&format!("assets/minecraft/textures/{}.png", short(id))).and_then(|d| decode_png(&d).ok())?;
        let side = img.width.min(img.height).max(1);
        let mut tile = [0u8; 1024];
        let mut partial = 0;
        let mut clear = 0;
        for y in 0..16u32 {
            for x in 0..16u32 {
                let sx = x * side / 16;
                let sy = y * side / 16;
                let si = ((sy * img.width + sx) * 4) as usize;
                let di = ((y * 16 + x) * 4) as usize;
                tile[di..di + 4].copy_from_slice(&img.rgba[si..si + 4]);
                match tile[di + 3] {
                    0 => clear += 1,
                    255 => {}
                    _ => partial += 1,
                }
            }
        }
        let alpha = if partial > 16 {
            Alpha::Translucent
        } else if clear + partial > 0 {
            Alpha::Cutout
        } else {
            Alpha::Opaque
        };
        Some((tile, alpha))
    }

    /// The atlas slot of a texture, loading it the first time.
    fn slot(&mut self, id: &str) -> u16 {
        let key = short(id).to_string();
        if let Some(&s) = self.slots.get(&key) {
            return s;
        }
        let slot = match self.load_tile(&key) {
            Some((tile, alpha)) if self.tiles.len() < u16::MAX as usize => {
                self.tiles.push(tile);
                self.tile_alpha.push(alpha);
                (self.tiles.len() - 1) as u16
            }
            _ => 1,
        };
        self.slots.insert(key, slot);
        slot
    }

    fn model_json(&mut self, id: &str) -> Option<Value> {
        let key = short(id).to_string();
        if let Some(v) = self.json.get(&key) {
            return v.clone();
        }
        let v = self
            .zip
            .read(&format!("assets/minecraft/models/{key}.json"))
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok());
        self.json.insert(key, v.clone());
        v
    }

    /// A model with its parents folded in and its textures turned into
    /// atlas slots. `None` for models with no boxes (chests, signs, air).
    fn model(&mut self, id: &str) -> Option<(Arc<Vec<Element>>, Alpha)> {
        let key = short(id).to_string();
        if let Some(m) = self.models.get(&key) {
            return m.clone();
        }
        let made = self.make_model(&key);
        self.models.insert(key, made.clone());
        made
    }

    /// A model and its parents (child first), and their textures merged.
    fn chain(&mut self, id: &str) -> (Vec<Value>, HashMap<String, String>) {
        let mut chain = Vec::new();
        let mut next = Some(short(id).to_string());
        while let Some(name) = next.take() {
            if chain.len() > 16 || name.starts_with("builtin/") {
                break;
            }
            let Some(v) = self.model_json(&name) else { break };
            next = v.get("parent").and_then(|p| p.as_str()).map(|p| short(p).to_string());
            chain.push(v);
        }
        let mut textures: HashMap<String, String> = HashMap::new();
        for v in chain.iter().rev() {
            if let Some(Value::Object(t)) = v.get("textures") {
                for (k, val) in t {
                    if let Some(s) = val.as_str() {
                        textures.insert(k.clone(), s.to_string());
                    }
                }
            }
        }
        (chain, textures)
    }

    fn make_model(&mut self, id: &str) -> Option<(Arc<Vec<Element>>, Alpha)> {
        let (chain, textures) = self.chain(id);
        let resolve = |name: &str| -> Option<String> {
            let mut cur = name.to_string();
            for _ in 0..10 {
                match cur.strip_prefix('#') {
                    Some(r) => cur = textures.get(r)?.clone(),
                    None => return Some(cur),
                }
            }
            None
        };
        let elements = chain.iter().find_map(|v| v.get("elements").and_then(|e| e.as_array()).cloned())?;
        let mut out = Vec::new();
        let mut alpha = Alpha::Opaque;
        for e in &elements {
            let (Some(from), Some(to)) = (f3(e.get("from")), f3(e.get("to"))) else { continue };
            let rotation = e.get("rotation").and_then(|r| {
                let axis = match r.get("axis")?.as_str()? {
                    "x" => 0,
                    "y" => 1,
                    _ => 2,
                };
                Some(ElementRotation {
                    origin: f3(r.get("origin")).unwrap_or([8.0; 3]),
                    axis,
                    angle: r.get("angle").and_then(|a| a.as_f64()).unwrap_or(0.0) as f32,
                })
            });
            let mut faces: [Option<FaceDef>; 6] = Default::default();
            if let Some(Value::Object(fs)) = e.get("faces") {
                for (name, f) in fs {
                    let Some(dir) = Dir::from_name(name.as_str()) else { continue };
                    let tex = f.get("texture").and_then(|t| t.as_str()).and_then(|t| resolve(t));
                    let slot = match tex {
                        Some(t) => self.slot(&t),
                        None => 1,
                    };
                    alpha = match (alpha, self.tile_alpha[slot as usize]) {
                        (Alpha::Translucent, _) | (_, Alpha::Translucent) => Alpha::Translucent,
                        (Alpha::Cutout, _) | (_, Alpha::Cutout) => Alpha::Cutout,
                        _ => Alpha::Opaque,
                    };
                    let uv = f.get("uv").and_then(|u| u.as_array()).and_then(|a| {
                        Some([
                            a.first()?.as_f64()? as f32,
                            a.get(1)?.as_f64()? as f32,
                            a.get(2)?.as_f64()? as f32,
                            a.get(3)?.as_f64()? as f32,
                        ])
                    });
                    faces[dir as usize] = Some(FaceDef {
                        uv,
                        texture: slot,
                        cull: f.get("cullface").and_then(|c| c.as_str()).and_then(Dir::from_name),
                        rotation: f.get("rotation").and_then(|r| r.as_u64()).unwrap_or(0) as u16 % 360,
                        tint: f.get("tintindex").is_some(),
                    });
                }
            }
            out.push(Element {
                from,
                to,
                rotation,
                faces,
                shade: e.get("shade").and_then(|s| s.as_bool()).unwrap_or(true),
            });
        }
        if out.is_empty() {
            return None;
        }
        Some((Arc::new(out), alpha))
    }

    fn placed(&mut self, apply: &Value) -> Option<(Placed, Alpha, String)> {
        // A list means "pick one at random": take the first.
        let apply = match apply {
            Value::Array(a) => a.first()?,
            v => v,
        };
        let name = apply.get("model")?.as_str()?;
        let x = apply.get("x").and_then(|v| v.as_u64()).unwrap_or(0) as u16 % 360;
        let y = apply.get("y").and_then(|v| v.as_u64()).unwrap_or(0) as u16 % 360;
        let (elements, alpha) = self.model(name)?;
        Some((Placed { elements, x, y }, alpha, format!("{}|{x}|{y}", short(name))))
    }
}

/// The model an item shows in the inventory, from its item definition
/// (the first plain model inside it), with its tints.
fn item_model(def: &Value) -> Option<(String, Vec<[u8; 3]>)> {
    fn find(v: &Value) -> Option<&Value> {
        match v {
            Value::Object(m) => {
                let plain = m.get("type").and_then(|t| t.as_str()).map(|t| short(t) == "model").unwrap_or(false);
                if plain && m.get("model").and_then(|x| x.as_str()).is_some() {
                    return Some(v);
                }
                m.values().find_map(find)
            }
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    let m = find(def.get("model")?)?;
    let tints = m
        .get("tints")
        .and_then(|t| t.as_array())
        .map(|ts| {
            ts.iter()
                .map(|t| {
                    let rgb = |c: i64| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                    match t.get("type").and_then(|x| x.as_str()).map(short) {
                        Some("grass") => [145, 189, 89],
                        Some("foliage") => [72, 181, 24],
                        Some("dye") | Some("firework") | Some("potion") | Some("map_color") | Some("team") => {
                            rgb(t.get("default").and_then(|d| d.as_f64()).unwrap_or(-1.0) as i64)
                        }
                        Some("constant") => rgb(t.get("value").and_then(|d| d.as_f64()).unwrap_or(-1.0) as i64),
                        _ => [255, 255, 255],
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Some((m.get("model")?.as_str()?.to_string(), tints))
}

impl<'z> Builder<'z> {
    /// One item's inventory icon (32×32 RGBA).
    fn icon(&mut self, item: &str) -> Vec<u8> {
        let def = self.zip.read(&format!("assets/minecraft/items/{item}.json")).and_then(|d| serde_json::from_slice::<Value>(&d).ok());
        let (model, tints) = def.as_ref().and_then(item_model).unwrap_or_else(|| (format!("item/{item}"), Vec::new()));
        let tint = |i: usize| tints.get(i).copied().unwrap_or([255, 255, 255]);
        let (chain, textures) = self.chain(&model);
        let has_elements = chain.iter().any(|v| v.get("elements").is_some());
        let flat = textures.contains_key("layer0") && !has_elements;
        if flat {
            // Flat items: the layers on top of each other, doubled in size.
            let mut out = vec![0u8; model::ICON * model::ICON * 4];
            for layer in 0..5 {
                let Some(tex) = textures.get(&format!("layer{layer}")) else { break };
                let Some((tile, _)) = self.load_tile(tex) else { continue };
                let t = tint(layer);
                for y in 0..model::ICON {
                    for x in 0..model::ICON {
                        let si = ((y / 2) * 16 + x / 2) * 4;
                        if tile[si + 3] < 128 {
                            continue;
                        }
                        let di = (y * model::ICON + x) * 4;
                        for k in 0..3 {
                            out[di + k] = (tile[si + k] as u32 * t[k] as u32 / 255) as u8;
                        }
                        out[di + 3] = 255;
                    }
                }
            }
            return out;
        }
        match self.model(&model) {
            Some((elements, _)) => {
                let quads = model::bake_local(&[Placed { elements, x: 0, y: 0 }]);
                let tiles = &self.tiles;
                model::render_icon(&quads, tint(0), |slot, u, v| {
                    let tile = &tiles[(slot as usize).min(tiles.len() - 1)];
                    let (x, y) = ((u.clamp(0.0, 15.99)) as usize, (v.clamp(0.0, 15.99)) as usize);
                    let i = (y * 16 + x) * 4;
                    [tile[i], tile[i + 1], tile[i + 2], tile[i + 3]]
                })
            }
            None => vec![0u8; model::ICON * model::ICON * 4],
        }
    }
}

/// One face of a hand-made box: a texture slot, its uv (0..16 in the slot)
/// and how far it's turned.
fn hand_face(slot: u16, uv: [f32; 4], rotation: u16) -> Option<FaceDef> {
    Some(FaceDef { uv: Some(uv), texture: slot, cull: None, rotation, tint: false })
}

/// A box from `from` to `to` (0..16) with faces in the game's order
/// (down, up, north, south, west, east).
fn hand_box(from: [f32; 3], to: [f32; 3], faces: [Option<FaceDef>; 6]) -> Element {
    Element { from, to, rotation: None, faces, shade: true }
}

impl<'z> Builder<'z> {
    /// A part of a bigger texture (an entity's skin) as its own tile:
    /// (slot, u extent, v extent) in the tile's 0..16 space. Parts bigger
    /// than 16 pixels are shrunk to fit.
    fn region(&mut self, texture: &str, x: u32, y: u32, w: u32, h: u32) -> (u16, f32, f32) {
        let key = format!("{texture}@{x},{y},{w},{h}");
        let img_key = format!("img:{texture}");
        if let Some(&slot) = self.slots.get(&key) {
            let scale = 16.0 / (w.max(h).max(16)) as f32;
            return (slot, w as f32 * scale, h as f32 * scale);
        }
        let image = match self.images.get(&img_key) {
            Some(i) => i.clone(),
            None => {
                let i = self
                    .zip
                    .read(&format!("assets/minecraft/textures/{texture}.png"))
                    .and_then(|d| decode_png(&d).ok())
                    .map(Arc::new);
                self.images.insert(img_key, i.clone());
                i
            }
        };
        let Some(img) = image else { return (1, 16.0, 16.0) };
        // Entity skins are 64 wide, or a multiple for high-res packs.
        let k = (img.width / 64).max(1);
        let big = w.max(h).max(16) as f32;
        let mut tile = [0u8; 1024];
        let mut clear = 0;
        for ty in 0..16u32 {
            for tx in 0..16u32 {
                let (fx, fy) = (tx as f32 * big / 16.0, ty as f32 * big / 16.0);
                if fx >= w as f32 || fy >= h as f32 {
                    continue;
                }
                let sx = (x + fx as u32) * k;
                let sy = (y + fy as u32) * k;
                if sx >= img.width || sy >= img.height {
                    continue;
                }
                let si = ((sy * img.width + sx) * 4) as usize;
                let di = ((ty * 16 + tx) * 4) as usize;
                tile[di..di + 4].copy_from_slice(&img.rgba[si..si + 4]);
                if tile[di + 3] < 128 {
                    clear += 1;
                }
            }
        }
        if self.tiles.len() >= u16::MAX as usize {
            return (1, 16.0, 16.0);
        }
        self.tiles.push(tile);
        self.tile_alpha.push(if clear > 0 { Alpha::Cutout } else { Alpha::Opaque });
        let slot = (self.tiles.len() - 1) as u16;
        self.slots.insert(key, slot);
        let scale = 16.0 / big;
        (slot, w as f32 * scale, h as f32 * scale)
    }

    /// The game's letters (`font/ascii`), one tile each, for sign writing:
    /// (slot, advance in font pixels) for each code below 128.
    fn glyphs(&mut self) -> Vec<(u16, f32)> {
        let Some(img) = self.zip.read("assets/minecraft/textures/font/ascii.png").and_then(|d| decode_png(&d).ok()) else { return Vec::new() };
        let k = (img.width / 128).max(1);
        let mut out = vec![(1u16, 6.0f32); 128];
        for c in 32..127u32 {
            let (gx, gy) = ((c % 16) * 8, (c / 16) * 8);
            let mut tile = [0u8; 1024];
            let mut right = 0;
            for y in 0..8u32 {
                for x in 0..8u32 {
                    let (sx, sy) = ((gx + x) * k, (gy + y) * k);
                    if sx >= img.width || sy >= img.height {
                        continue;
                    }
                    let si = ((sy * img.width + sx) * 4) as usize;
                    if img.rgba[si + 3] > 0 {
                        right = right.max(x + 1);
                        // Twice the size, white: the vertex colour inks it.
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let di = (((y * 2 + dy) * 16 + x * 2 + dx) * 4) as usize;
                            tile[di..di + 4].copy_from_slice(&[255, 255, 255, 255]);
                        }
                    }
                }
            }
            if self.tiles.len() >= u16::MAX as usize {
                break;
            }
            self.tiles.push(tile);
            self.tile_alpha.push(Alpha::Cutout);
            let slot = (self.tiles.len() - 1) as u16;
            let advance = if c == 32 { 4.0 } else { right as f32 + 1.0 };
            out[c as usize] = (slot, advance);
        }
        out
    }

    /// A face showing part of an entity texture.
    fn skin(&mut self, texture: &str, x: u32, y: u32, w: u32, h: u32, rotation: u16) -> Option<FaceDef> {
        let (slot, u, v) = self.region(texture, x, y, w, h);
        hand_face(slot, [0.0, 0.0, u, v], rotation)
    }

    /// Models for blocks the game draws as entities (chests, beds, signs,
    /// shulker boxes): boxes with their entity textures. Front facing north
    /// before turning.
    fn special(&mut self, name: &str, props: &[(&str, &str)]) -> Option<(Vec<Element>, u16)> {
        let prop = |k: &str| props.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
        let turn = |f: Option<&str>| match f {
            Some("east") => 90,
            Some("south") => 180,
            Some("west") => 270,
            _ => 0,
        };
        if name == "chest" || name == "trapped_chest" || name == "ender_chest" || name.ends_with("copper_chest") {
            let tex = match name {
                "trapped_chest" => "entity/chest/trapped".to_string(),
                "ender_chest" => "entity/chest/ender".to_string(),
                "chest" => "entity/chest/normal".to_string(),
                n => {
                    let t = format!("entity/chest/{}", n.trim_end_matches("_chest").replace("waxed_", ""));
                    if self.zip.has(&format!("assets/minecraft/textures/{t}.png")) { t } else { "entity/chest/normal".into() }
                }
            };
            // Joined chests reach over to the other half.
            let (x1, x2) = match prop("type") {
                Some("left") => (1.0, 16.0),
                Some("right") => (0.0, 15.0),
                _ => (1.0, 15.0),
            };
            let t = tex.as_str();
            let body = hand_box([x1, 0.0, 1.0], [x2, 10.0, 15.0], [
                self.skin(t, 28, 19, 14, 14, 0),
                self.skin(t, 14, 19, 14, 14, 0),
                self.skin(t, 14, 33, 14, 10, 0),
                self.skin(t, 42, 33, 14, 10, 0),
                self.skin(t, 0, 33, 14, 10, 0),
                self.skin(t, 28, 33, 14, 10, 0),
            ]);
            let lid = hand_box([x1, 9.0, 1.0], [x2, 14.0, 15.0], [
                self.skin(t, 28, 0, 14, 14, 0),
                self.skin(t, 14, 0, 14, 14, 0),
                self.skin(t, 14, 14, 14, 5, 0),
                self.skin(t, 42, 14, 14, 5, 0),
                self.skin(t, 0, 14, 14, 5, 0),
                self.skin(t, 28, 14, 14, 5, 0),
            ]);
            let mut parts = vec![body, lid];
            // The latch: in the middle, or half on each side of a join.
            let (lx1, lx2) = match prop("type") {
                Some("left") => (15.0, 16.0),
                Some("right") => (0.0, 1.0),
                _ => (7.0, 9.0),
            };
            let latch = self.skin(t, 1, 1, 2, 4, 0);
            parts.push(hand_box([lx1, 7.0, 0.0], [lx2, 11.0, 1.0], std::array::from_fn(|_| latch.clone())));
            return Some((parts, turn(prop("facing"))));
        }
        if let Some(colour) = name.strip_suffix("_bed") {
            let t = format!("entity/bed/{colour}");
            let t = t.as_str();
            let head = prop("part") == Some("head");
            let v0 = if head { 0 } else { 22 };
            // The mattress lies flat; its 16×16 face is on top.
            let mattress = hand_box([0.0, 3.0, 0.0], [16.0, 9.0, 16.0], [
                self.skin(t, 28, v0 + 6, 16, 16, 0),
                self.skin(t, 6, v0 + 6, 16, 16, 0),
                if head { self.skin(t, 6, v0, 16, 6, 0) } else { None },
                if head { None } else { self.skin(t, 22, v0, 16, 6, 180) },
                self.skin(t, 0, v0 + 6, 6, 16, 90),
                self.skin(t, 22, v0 + 6, 6, 16, 270),
            ]);
            let mut parts = vec![mattress];
            let leg = self.skin(t, 50, 3, 3, 3, 0);
            let z = if head { 0.0 } else { 13.0 };
            for x in [0.0, 13.0] {
                parts.push(hand_box([x, 0.0, z], [x + 3.0, 3.0, z + 3.0], [None, None, leg.clone(), leg.clone(), leg.clone(), leg.clone()]));
            }
            return Some((parts, turn(prop("facing"))));
        }
        if name.ends_with("shulker_box") {
            let colour = name.trim_end_matches("shulker_box").trim_end_matches('_');
            let t = if colour.is_empty() { "entity/shulker/shulker".to_string() } else { format!("entity/shulker/shulker_{colour}") };
            let t = t.as_str();
            let side_lid = self.skin(t, 0, 16, 16, 12, 0);
            let side_base = self.skin(t, 0, 48, 16, 4, 0);
            let lid = hand_box([0.0, 4.0, 0.0], [16.0, 16.0, 16.0], [
                None,
                self.skin(t, 16, 0, 16, 16, 0),
                side_lid.clone(),
                side_lid.clone(),
                side_lid.clone(),
                side_lid,
            ]);
            let base = hand_box([0.0, 0.0, 0.0], [16.0, 4.0, 16.0], [
                self.skin(t, 32, 28, 16, 16, 0),
                None,
                side_base.clone(),
                side_base.clone(),
                side_base.clone(),
                side_base,
            ]);
            return Some((vec![lid, base], 0));
        }
        if name == "end_portal" || name == "end_gateway" {
            // A starry surface (the game draws it with a special effect).
            let t = if self.zip.has("assets/minecraft/textures/entity/end_portal.png") { "entity/end_portal" } else { "block/obsidian" };
            let face = self.skin(t, 0, 0, 16, 16, 0);
            let top = hand_box([0.0, 12.0, 0.0], [16.0, 12.0, 16.0], [face.clone(), face, None, None, None, None]);
            return Some((vec![top], 0));
        }
        if let Some((turn, _, _)) = model::sign_frame(name, props) {
            let hanging = name.contains("hanging");
            let wood = name
                .trim_end_matches("_wall_hanging_sign")
                .trim_end_matches("_hanging_sign")
                .trim_end_matches("_wall_sign")
                .trim_end_matches("_sign");
            if hanging {
                let t = format!("entity/signs/hanging/{wood}");
                let t = t.as_str();
                let front = self.skin(t, 2, 14, 14, 10, 0);
                let back = self.skin(t, 18, 14, 14, 10, 0);
                let edge = self.skin(t, 0, 14, 2, 10, 0);
                let top = self.skin(t, 2, 12, 14, 2, 0);
                let board = hand_box([1.0, 0.0, 7.0], [15.0, 10.0, 9.0], [top.clone(), top, back, front, edge.clone(), edge]);
                let mut parts = vec![board];
                if name.ends_with("_wall_hanging_sign") {
                    let bar_top = self.skin(t, 4, 0, 16, 4, 0);
                    let bar_side = self.skin(t, 4, 4, 16, 2, 0);
                    let bar_end = self.skin(t, 0, 4, 4, 2, 0);
                    parts.push(hand_box([0.0, 14.0, 4.0], [16.0, 16.0, 12.0], [bar_top.clone(), bar_top, bar_side.clone(), bar_side, bar_end.clone(), bar_end]));
                }
                // The chains it hangs from.
                let chain = self.skin(t, 0, 6, 3, 6, 0);
                for x in [3.0, 11.5] {
                    parts.push(hand_box([x, 10.0, 8.0], [x + 1.5, 16.0, 8.0], [None, None, chain.clone(), chain.clone(), None, None]));
                }
                return Some((parts, turn));
            }
            let t = format!("entity/signs/{wood}");
            let t = t.as_str();
            let front = self.skin(t, 2, 2, 24, 12, 0);
            let back = self.skin(t, 28, 2, 24, 12, 0);
            let edge = self.skin(t, 0, 2, 2, 12, 0);
            let top = self.skin(t, 2, 0, 24, 2, 0);
            if name.ends_with("_wall_sign") {
                // Against the wall behind it (north before turning), writing
                // facing out.
                let board = hand_box([0.0, 4.5, 0.0], [16.0, 12.5, 1.5], [top.clone(), top, back, front, edge.clone(), edge]);
                return Some((vec![board], turn));
            }
            let stick_side = self.skin(t, 0, 16, 2, 14, 0);
            let stick = hand_box([7.25, 0.0, 7.25], [8.75, 9.5, 8.75], [None, None, stick_side.clone(), stick_side.clone(), stick_side.clone(), stick_side]);
            let board = hand_box([0.0, 9.0, 7.25], [16.0, 17.0, 8.75], [top.clone(), top, back, front, edge.clone(), edge]);
            return Some((vec![stick, board], turn));
        }
        if let Some(colour) = name.strip_suffix("_wall_banner").or_else(|| name.strip_suffix("_banner")) {
            let _ = colour;
            let t = if self.zip.has("assets/minecraft/textures/entity/banner_base.png") { "entity/banner_base" } else { "entity/banner/base" };
            let tinted = |f: Option<FaceDef>| f.map(|f| FaceDef { tint: true, ..f });
            let flag_front = tinted(self.skin(t, 1, 1, 20, 40, 0));
            let flag_back = tinted(self.skin(t, 22, 1, 20, 40, 0));
            let flag_side = tinted(self.skin(t, 0, 1, 1, 40, 0));
            let flag_top = tinted(self.skin(t, 1, 0, 20, 1, 0));
            let bar_front = self.skin(t, 2, 44, 20, 2, 0);
            let bar_top = self.skin(t, 2, 42, 20, 2, 0);
            let bar_end = self.skin(t, 0, 44, 2, 2, 0);
            let k = 2.0 / 3.0;
            if name.ends_with("_wall_banner") {
                // Hanging on the wall behind it (north before turning).
                let bar = hand_box([1.33, 14.0, 0.0], [14.67, 14.0 + 2.0 * k, 2.0 * k], [bar_top.clone(), bar_top, bar_front.clone(), bar_front, bar_end.clone(), bar_end]);
                let flag = hand_box([1.33, 14.0 - 40.0 * k, 1.33], [14.67, 14.0, 1.33 + k], [flag_top.clone(), flag_top, flag_back, flag_front, flag_side.clone(), flag_side]);
                return Some((vec![bar, flag], (model::facing_turn(prop("facing")) + 180) % 360));
            }
            let pole_side = self.skin(t, 44, 2, 2, 42, 0);
            let pole = hand_box([7.33, 0.0, 7.33], [8.67, 42.0 * k, 8.67], [None, self.skin(t, 46, 0, 2, 2, 0), pole_side.clone(), pole_side.clone(), pole_side.clone(), pole_side]);
            let top = 42.0 * k;
            let bar = hand_box([1.33, top - 2.0 * k, 7.33], [14.67, top, 8.67], [bar_top.clone(), bar_top, bar_front.clone(), bar_front, bar_end.clone(), bar_end]);
            let flag = hand_box([1.33, top - 2.0 * k - 40.0 * k, 8.67], [14.67, top - 2.0 * k, 8.67 + k], [flag_top.clone(), flag_top, flag_back, flag_front, flag_side.clone(), flag_side]);
            return Some((vec![pole, bar, flag], model::rotation_turn(prop("rotation"))));
        }
        let skull = name.strip_suffix("_wall_skull").or_else(|| name.strip_suffix("_wall_head")).or_else(|| name.strip_suffix("_skull")).or_else(|| name.strip_suffix("_head"));
        if let Some(kind) = skull {
            let t = match kind {
                "skeleton" => "entity/skeleton/skeleton",
                "wither_skeleton" => "entity/skeleton/wither_skeleton",
                "zombie" => "entity/zombie/zombie",
                "creeper" => "entity/creeper/creeper",
                "player" => "entity/player/wide/steve",
                _ => return None,
            };
            // The head box of the mob's own texture, face to the south
            // (rotation 0, like signs).
            let faces = [
                self.skin(t, 16, 0, 8, 8, 0),
                self.skin(t, 8, 0, 8, 8, 0),
                self.skin(t, 24, 8, 8, 8, 0),
                self.skin(t, 8, 8, 8, 8, 0),
                self.skin(t, 0, 8, 8, 8, 0),
                self.skin(t, 16, 8, 8, 8, 0),
            ];
            if name.contains("_wall_") {
                // On the wall behind it (north before turning).
                let head = hand_box([4.0, 4.0, 0.0], [12.0, 12.0, 8.0], faces);
                return Some((vec![head], (model::facing_turn(prop("facing")) + 180) % 360));
            }
            let head = hand_box([4.0, 0.0, 4.0], [12.0, 8.0, 12.0], faces);
            return Some((vec![head], model::rotation_turn(prop("rotation"))));
        }
        None
    }
}

/// Every item's icon, in item-id order, in a grid of 32×32 tiles.
pub struct ItemAtlas {
    pub width: u32,
    pub height: u32,
    pub columns: u32,
    pub pixels: Vec<u8>,
}

fn when_matches(cond: &Value, props: &[(&str, &str)]) -> bool {
    if let Some(Value::Array(any)) = cond.get("OR") {
        return any.iter().any(|c| when_matches(c, props));
    }
    if let Some(Value::Array(all)) = cond.get("AND") {
        return all.iter().all(|c| when_matches(c, props));
    }
    let Value::Object(map) = cond else { return true };
    map.iter().all(|(k, want)| {
        let have = props.iter().find(|(n, _)| n == k).map(|(_, v)| *v);
        let want = value_str(want);
        match have {
            Some(have) => match want.strip_prefix('!') {
                Some(not) => not.split('|').all(|w| w != have),
                None => want.split('|').any(|w| w == have),
            },
            None => false,
        }
    })
}

fn variant_matches(key: &str, props: &[(&str, &str)]) -> bool {
    key.split(',').filter(|p| !p.is_empty()).all(|pair| match pair.split_once('=') {
        Some((k, v)) => props.iter().any(|(n, have)| *n == k && *have == v),
        None => false,
    })
}

/// Every block state's model, and the texture atlas.
pub fn build(zip: &Zip) -> Result<(ModelSet, Atlas, ItemAtlas), String> {
    if !zip.has("assets/minecraft/blockstates/stone.json") {
        return Err("The game files have no block models".into());
    }
    let mut b = Builder::new(zip);
    let n = STATE_COUNT as usize;
    let empty: Arc<Vec<Quad>> = Arc::new(Vec::new());
    let mut placed_per_state: Vec<(Vec<Placed>, Alpha, String)> = Vec::with_capacity(n);
    for (i, block) in BLOCKS.iter().enumerate() {
        let first = block.first as usize;
        let end = BLOCKS.get(i + 1).map(|n| n.first as usize).unwrap_or(n);
        let file = zip
            .read(&format!("assets/minecraft/blockstates/{}.json", block.name))
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok());
        for state in first..end {
            let props = state_props(state as u32);
            let mut list = Vec::new();
            let mut alpha = Alpha::Opaque;
            let mut key = String::new();
            let mut add = |b: &mut Builder, apply: &Value| {
                if let Some((p, a, k)) = b.placed(apply) {
                    if a != Alpha::Opaque && alpha != Alpha::Translucent {
                        alpha = a;
                    }
                    key.push_str(&k);
                    key.push(';');
                    list.push(p);
                }
            };
            if let Some(file) = &file {
                if let Some(Value::Object(vars)) = file.get("variants") {
                    if let Some((_, apply)) = vars.iter().find(|(k, _)| variant_matches(k, &props)) {
                        add(&mut b, apply);
                    }
                } else if let Some(Value::Array(parts)) = file.get("multipart") {
                    for part in parts {
                        let ok = part.get("when").map(|w| when_matches(w, &props)).unwrap_or(true);
                        if ok {
                            if let Some(apply) = part.get("apply") {
                                add(&mut b, apply);
                            }
                        }
                    }
                }
            }
            if list.is_empty() {
                if let Some((elements, y)) = b.special(block.name, &props) {
                    key = format!("special:{}:{}", block.name, state);
                    alpha = Alpha::Cutout;
                    list.push(Placed { elements: Arc::new(elements), x: 0, y });
                }
            }
            placed_per_state.push((list, alpha, key));
        }
    }
    let water = b.slot("block/water_still");
    let lava = b.slot("block/lava_still");

    // Item icons (block items may add textures, so before the atlas size).
    let items = crate::proto::registries::ITEMS;
    let icon_cols = 64u32;
    let icon_rows = (items.len() as u32).div_ceil(icon_cols);
    let iw = (icon_cols as usize) * model::ICON;
    let mut icon_px = vec![0u8; iw * icon_rows as usize * model::ICON * 4];
    for (i, item) in items.iter().enumerate().skip(1) {
        let icon = b.icon(item);
        let (col, row) = (i % icon_cols as usize, i / icon_cols as usize);
        for y in 0..model::ICON {
            let dst = ((row * model::ICON + y) * iw + col * model::ICON) * 4;
            icon_px[dst..dst + model::ICON * 4].copy_from_slice(&icon[y * model::ICON * 4..(y + 1) * model::ICON * 4]);
        }
    }
    let item_atlas = ItemAtlas { width: iw as u32, height: icon_rows * model::ICON as u32, columns: icon_cols, pixels: icon_px };

    // Mob models, with their faces cut from the mobs' own textures.
    let mut mobs = HashMap::new();
    for name in crate::proto::registries::ENTITY_TYPES {
        let Some(def) = crate::world::mobs::def(name) else { continue };
        let find = |list: &[&str]| list.iter().find(|t| zip.has(&format!("assets/minecraft/textures/{t}.png"))).map(|t| t.to_string());
        let Some(main) = find(def.textures) else { continue };
        let second = find(def.layer2);
        let mut parts = Vec::new();
        for part in &def.parts {
            let tex = if part.layer == 1 {
                match &second {
                    Some(t) => t.clone(),
                    None => continue,
                }
            } else {
                main.clone()
            };
            let faces = crate::world::mobs::unwrap(part).map(|(x, y, w, h)| if w == 0 || h == 0 { None } else { Some(b.region(&tex, x, y, w, h)) });
            parts.push((*part, faces));
        }
        mobs.insert(name.to_string(), Arc::new(crate::world::mobs::MobModel { parts }));
    }
    let glyphs = b.glyphs();
    // Banner patterns: the flag's front and back of each picture.
    let mut banner_layers = HashMap::new();
    for p in crate::world::banner::all() {
        let t = format!("entity/banner/{p}");
        if b.zip.has(&format!("assets/minecraft/textures/{t}.png")) {
            let front = b.region(&t, 1, 1, 20, 40);
            let back = b.region(&t, 22, 1, 20, 40);
            banner_layers.insert(p.to_string(), (front, back));
        }
    }
    // Blank slots for other players' skins, filled in when they arrive.
    let per_skin = crate::world::mobs::def("player").map(|d| d.parts.len() as u16 * 6).unwrap_or(0);
    let skin_count = per_skin * crate::skins::MAX_SKINS;
    let skin_base = b.tiles.len() as u16;
    for _ in 0..skin_count {
        if b.tiles.len() >= u16::MAX as usize {
            break;
        }
        b.tiles.push([0u8; 1024]);
        b.tile_alpha.push(Alpha::Cutout);
    }
    let skin_slots = (skin_base, (b.tiles.len() as u16).saturating_sub(skin_base));
    let rows = (b.tiles.len() as u32).div_ceil(ATLAS_COLUMNS).max(1);
    b.atlas.height = rows * 16;
    let atlas = b.atlas;

    let mut cache: HashMap<String, Arc<Vec<Quad>>> = HashMap::new();
    let mut quads = Vec::with_capacity(n);
    let mut full_opaque = Vec::with_capacity(n);
    let mut translucent = Vec::with_capacity(n);
    for (list, alpha, key) in &placed_per_state {
        if list.is_empty() {
            quads.push(empty.clone());
        } else {
            let q = cache.entry(key.clone()).or_insert_with(|| Arc::new(model::bake(list, &atlas))).clone();
            quads.push(q);
        }
        full_opaque.push(*alpha == Alpha::Opaque && model::is_full_cube(list));
        translucent.push(*alpha == Alpha::Translucent);
    }

    let (w, h) = (atlas.width as usize, atlas.height as usize);
    let mut pixels = vec![0u8; w * h * 4];
    for (slot, tile) in b.tiles.iter().enumerate() {
        let (col, row) = (slot % ATLAS_COLUMNS as usize, slot / ATLAS_COLUMNS as usize);
        for y in 0..16 {
            let dst = ((row * 16 + y) * w + col * 16) * 4;
            pixels[dst..dst + 64].copy_from_slice(&tile[y * 64..y * 64 + 64]);
        }
    }
    Ok((
        ModelSet { atlas, quads, full_opaque, translucent, water, lava, mobs, glyphs, skin_slots, banner_layers },
        Atlas { width: atlas.width, height: atlas.height, pixels },
        item_atlas,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn png(w: u32, h: u32, ctype: u8, rows: &[Vec<u8>]) -> Vec<u8> {
        fn chunk(out: &mut Vec<u8>, kind: &[u8], body: &[u8]) {
            out.extend((body.len() as u32).to_be_bytes());
            out.extend(kind);
            out.extend(body);
            out.extend([0, 0, 0, 0]); // CRC isn't checked
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut hdr = Vec::new();
        hdr.extend(w.to_be_bytes());
        hdr.extend(h.to_be_bytes());
        hdr.extend([8, ctype, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &hdr);
        let mut raw = Vec::new();
        for r in rows {
            raw.extend(r);
        }
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&raw).unwrap();
        chunk(&mut out, b"IDAT", &z.finish().unwrap());
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn png_filters_decode() {
        // 2×2 RGBA: row 0 unfiltered, row 1 "up" filtered (adds row 0).
        let rows = vec![vec![0, 10, 20, 30, 255, 40, 50, 60, 128], vec![2, 1, 1, 1, 0, 2, 2, 2, 0]];
        let img = decode_png(&png(2, 2, 6, &rows)).unwrap();
        assert_eq!(&img.rgba[..8], &[10, 20, 30, 255, 40, 50, 60, 128]);
        assert_eq!(&img.rgba[8..], &[11, 21, 31, 255, 42, 52, 62, 128]);
        // Grey, "sub" filtered.
        let img = decode_png(&png(3, 1, 0, &[vec![1, 100, 5, 5]])).unwrap();
        assert_eq!(img.rgba, vec![100, 100, 100, 255, 105, 105, 105, 255, 110, 110, 110, 255]);
    }

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in files {
            let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(data).unwrap();
            let comp = z.finish().unwrap();
            let local = out.len() as u32;
            out.extend(0x0403_4b50u32.to_le_bytes());
            out.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend((comp.len() as u32).to_le_bytes());
            out.extend((data.len() as u32).to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend([0, 0]);
            out.extend(name.as_bytes());
            out.extend(&comp);
            central.extend(0x0201_4b50u32.to_le_bytes());
            central.extend([20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend((comp.len() as u32).to_le_bytes());
            central.extend((data.len() as u32).to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend([0; 12]);
            central.extend(local.to_le_bytes());
            central.extend(name.as_bytes());
        }
        let cd = out.len() as u32;
        out.extend(&central);
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend([0, 0, 0, 0]);
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((central.len() as u32).to_le_bytes());
        out.extend(cd.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn reads_a_jar_and_bakes_stone() {
        let tile_row = |c: u8| {
            let mut r = vec![0u8];
            for _ in 0..16 {
                r.extend([c, c, c, 255]);
            }
            r
        };
        let stone_png = png(16, 16, 6, &vec![tile_row(120); 16]);
        let chest_png = {
            let mut row = vec![0u8];
            for _ in 0..64 {
                row.extend([150, 100, 50, 255]);
            }
            png(64, 64, 6, &vec![row; 64])
        };
        let cube_all = br##"{"parent":"block/cube","textures":{"particle":"#all","down":"#all","up":"#all","north":"#all","east":"#all","south":"#all","west":"#all"}}"##;
        let cube = br##"{"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{
            "down":{"texture":"#down","cullface":"down"},"up":{"texture":"#up","cullface":"up"},
            "north":{"texture":"#north","cullface":"north"},"south":{"texture":"#south","cullface":"south"},
            "west":{"texture":"#west","cullface":"west"},"east":{"texture":"#east","cullface":"east"}}}]}"##;
        let jar = zip(&[
            ("assets/minecraft/blockstates/stone.json", br#"{"variants":{"":{"model":"minecraft:block/stone"}}}"#),
            ("assets/minecraft/models/block/stone.json", br#"{"parent":"minecraft:block/cube_all","textures":{"all":"minecraft:block/stone"}}"#),
            ("assets/minecraft/models/block/cube_all.json", cube_all),
            ("assets/minecraft/models/block/cube.json", cube),
            ("assets/minecraft/textures/block/stone.png", &stone_png),
            ("assets/minecraft/textures/entity/chest/normal.png", &chest_png),
            ("data/ignored.txt", b"x"),
        ]);
        let z = Zip::parse(&jar).unwrap();
        assert!(!z.has("data/ignored.txt"));
        assert!(z.names_under("data/minecraft/recipe/").is_empty());
        let (set, atlas, items) = build(&z).unwrap();
        assert_eq!(items.width, 64 * 32);
        assert_eq!(set.quads(1).len(), 6);
        assert!(set.is_full_opaque(1));
        assert!(!set.is_full_opaque(0));
        // Stone is slot 2 (after white and "missing"): its first pixel.
        let i = (2 * 16) * 4;
        assert_eq!(&atlas.pixels[i..i + 4], &[120, 120, 120, 255]);
        assert_eq!(atlas.width, 1024);
        // Chests are drawn by hand: body, lid and latch.
        let chest = crate::world::block::state_of("chest", &[]).unwrap();
        assert_eq!(set.quads(chest).len(), 18);
        assert!(!set.is_full_opaque(chest));
    }

    #[test]
    fn multipart_and_variant_matching() {
        let props = [("facing", "north"), ("half", "top"), ("waterlogged", "false")];
        assert!(variant_matches("facing=north,half=top", &props));
        assert!(!variant_matches("facing=east", &props));
        assert!(variant_matches("", &props));
        let cond: Value = serde_json::from_str(r#"{"OR":[{"facing":"east|west"},{"half":"top"}]}"#).unwrap();
        assert!(when_matches(&cond, &props));
        let cond: Value = serde_json::from_str(r#"{"facing":"south","waterlogged":false}"#).unwrap();
        assert!(!when_matches(&cond, &props));
    }
}
