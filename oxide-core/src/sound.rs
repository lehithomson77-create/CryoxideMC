//! Sounds. Like the textures, these are the game's own files from Mojang
//! (fetched only once the player has signed in and the game files are
//! here): the asset index says where each sound lives, `sounds.json` which
//! files make up each sound event. Each file is downloaded the first time
//! it's needed, decoded from Ogg Vorbis, and kept as a WAV for the app to
//! play.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;

use serde_json::Value;

use crate::{emit, Event};

const RESOURCES: &str = "https://resources.download.minecraft.net";

struct Request {
    event: String,
    volume: f32,
    pitch: f32,
}

static WORKER: OnceLock<Mutex<Sender<Request>>> = OnceLock::new();
static ENABLED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Turns sounds on once the game's files are here, keeping downloads in
/// `dir`.
pub fn enable(dir: PathBuf) {
    if let Ok(mut e) = ENABLED.lock() {
        *e = Some(dir);
    }
}

/// Plays a sound event ("block.stone.break") at a volume and pitch.
pub fn play(event: &str, volume: f32, pitch: f32) {
    if volume <= 0.01 || ENABLED.lock().map(|e| e.is_none()).unwrap_or(true) {
        return;
    }
    let sender = WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Request>();
        thread::spawn(move || {
            let mut library: Option<Library> = None;
            while let Ok(req) = rx.recv() {
                let Some(dir) = ENABLED.lock().ok().and_then(|e| e.clone()) else { continue };
                if library.is_none() {
                    library = Library::load(&dir).ok();
                }
                if let Some(lib) = library.as_mut() {
                    if let Some((path, vol, pitch)) = lib.resolve(&dir, &req.event) {
                        emit(Event::Sound {
                            path: path.to_string_lossy().into_owned(),
                            volume: (req.volume * vol).clamp(0.0, 1.0),
                            pitch: (req.pitch * pitch).clamp(0.5, 2.0),
                        });
                    }
                }
            }
        });
        Mutex::new(tx)
    });
    if let Ok(tx) = sender.lock() {
        let _ = tx.send(Request { event: event.to_string(), volume, pitch });
    }
}

/// Plays a sound at a place in the world, quieter with distance (gone by
/// 16 blocks, further for loud sounds).
pub fn play_at(event: &str, volume: f32, pitch: f32, from: [f64; 3], listener: [f64; 3]) {
    let d = ((from[0] - listener[0]).powi(2) + (from[1] - listener[1]).powi(2) + (from[2] - listener[2]).powi(2)).sqrt();
    let range = 16.0 * volume.max(1.0) as f64;
    let fade = (1.0 - d / range).clamp(0.0, 1.0) as f32;
    play(event, volume.min(1.0) * fade, pitch);
}

/// The asset index and `sounds.json`.
struct Library {
    /// "minecraft/sounds/dig/stone1.ogg" → hash
    objects: HashMap<String, String>,
    sounds: Value,
    counter: u32,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().user_agent("OxideMC").build()
}

fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    agent()
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .into_reader()
        .take(64 << 20)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn cached(path: &Path, fetch: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    if let Ok(d) = std::fs::read(path) {
        return Ok(d);
    }
    let d = fetch()?;
    let _ = std::fs::write(path, &d);
    Ok(d)
}

impl Library {
    fn load(dir: &Path) -> Result<Library, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let index = cached(&dir.join("index.json"), || {
            let manifest: Value = serde_json::from_slice(&get_bytes(crate::assets::MANIFEST)?).map_err(|e| e.to_string())?;
            let version = crate::proto::ids::GAME_VERSION;
            let url = manifest
                .get("versions")
                .and_then(|v| v.as_array())
                .and_then(|vs| vs.iter().find(|v| v.get("id").and_then(|i| i.as_str()) == Some(version)))
                .and_then(|v| v.get("url"))
                .and_then(|u| u.as_str())
                .ok_or("version not listed")?
                .to_string();
            let info: Value = serde_json::from_slice(&get_bytes(&url)?).map_err(|e| e.to_string())?;
            let index_url = info.pointer("/assetIndex/url").and_then(|u| u.as_str()).ok_or("no asset index")?;
            get_bytes(index_url)
        })?;
        let index: Value = serde_json::from_slice(&index).map_err(|e| e.to_string())?;
        let mut objects = HashMap::new();
        if let Some(Value::Object(map)) = index.get("objects") {
            for (k, v) in map {
                if k.starts_with("minecraft/sounds") {
                    if let Some(h) = v.get("hash").and_then(|h| h.as_str()) {
                        objects.insert(k.clone(), h.to_string());
                    }
                }
            }
        }
        let sounds_hash = objects.get("minecraft/sounds.json").cloned().ok_or("no sounds.json")?;
        let sounds = cached(&dir.join("sounds.json"), || get_bytes(&object_url(&sounds_hash)))?;
        let sounds: Value = serde_json::from_slice(&sounds).map_err(|e| e.to_string())?;
        Ok(Library { objects, sounds, counter: 0 })
    }

    /// A sound file for an event (one of its variants), as a WAV on disk,
    /// with its own volume and pitch.
    fn resolve(&mut self, dir: &Path, event: &str) -> Option<(PathBuf, f32, f32)> {
        let mut event = event.strip_prefix("minecraft:").unwrap_or(event).to_string();
        for _ in 0..4 {
            let list = self.sounds.get(event.as_str())?.get("sounds")?.as_array()?.clone();
            if list.is_empty() {
                return None;
            }
            self.counter = self.counter.wrapping_mul(1103515245).wrapping_add(12345);
            let pick = &list[(self.counter >> 8) as usize % list.len()];
            let (name, vol, pitch, is_event) = match pick {
                Value::String(s) => (s.clone(), 1.0, 1.0, false),
                v => (
                    v.get("name")?.as_str()?.to_string(),
                    v.get("volume").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                    v.get("pitch").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                    v.get("type").and_then(|t| t.as_str()) == Some("event"),
                ),
            };
            let name = name.strip_prefix("minecraft:").unwrap_or(&name).to_string();
            if is_event {
                event = name;
                continue;
            }
            let hash = self.objects.get(&format!("minecraft/sounds/{name}.ogg"))?.clone();
            let wav = dir.join(format!("{hash}.wav"));
            if !wav.exists() {
                let ogg = get_bytes(&object_url(&hash)).ok()?;
                let data = ogg_to_wav(&ogg)?;
                std::fs::write(&wav, data).ok()?;
            }
            return Some((wav, vol, pitch));
        }
        None
    }
}

fn object_url(hash: &str) -> String {
    format!("{RESOURCES}/{}/{hash}", &hash[..2.min(hash.len())])
}

/// Decodes Ogg Vorbis into a 16-bit WAV file's bytes.
fn ogg_to_wav(ogg: &[u8]) -> Option<Vec<u8>> {
    let mut reader = lewton::inside_ogg::OggStreamReader::new(Cursor::new(ogg)).ok()?;
    let channels = reader.ident_hdr.audio_channels as u16;
    let rate = reader.ident_hdr.audio_sample_rate;
    let mut samples: Vec<i16> = Vec::new();
    while let Ok(Some(packet)) = reader.read_dec_packet_itl() {
        samples.extend_from_slice(&packet);
        if samples.len() > 60 * rate as usize * channels as usize {
            break;
        }
    }
    Some(wav(&samples, channels.max(1), rate))
}

/// A WAV file of 16-bit samples.
fn wav(samples: &[i16], channels: u16, rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend(b"RIFF");
    out.extend((36 + data_len).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * channels as u32 * 2).to_le_bytes());
    out.extend((channels * 2).to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data_len.to_le_bytes());
    for s in samples {
        out.extend(s.to_le_bytes());
    }
    out
}

/// The sounds a block makes.
pub fn block_sounds(state: u16) -> crate::world::block_sounds::SoundType {
    use crate::world::block_sounds::{BLOCK_TYPE, TYPES};
    let i = crate::world::block::block_index(state as u32);
    let t = BLOCK_TYPE.get(i).copied().unwrap_or(5) as usize;
    TYPES.get(t).copied().unwrap_or(TYPES[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header() {
        let w = wav(&[0, 1, -1], 1, 44100);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
    }

    #[test]
    fn stone_sounds() {
        assert_eq!(block_sounds(1).2, "block.stone.break");
        let planks = crate::world::blocks::BLOCKS.iter().find(|b| b.name == "oak_planks").unwrap().first as u16;
        assert_eq!(block_sounds(planks).3, "block.wood.step");
    }
}
