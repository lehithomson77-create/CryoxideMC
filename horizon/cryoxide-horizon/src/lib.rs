//! CryoxideMC's door into the game engine. The iPhone app calls [`cryoxide_horizon_main`]
//! from its main thread; the game's window (winit) then becomes the app and that call
//! doesn't return. The launcher, shown over the title screen, asks the game for things
//! through the other functions here. This library also carries CryoxideMC's own
//! `oxide-core` (sign-in, skins, friends, server pings), so the app links one Rust library.
//!
//! Copyright (C) 2026 Frost Studios. GNU AGPL v3 or later, with the extra permission in
//! LICENSE-EXCEPTION.txt. The engine (Horizon) is GNU LGPL v3 or later.

use std::ffi::{CStr, CString, c_char};
use std::path::Path;

#[cfg(target_os = "ios")]
use horizon_client::game::cryoxide::{self as bridge, LauncherRequest};

// Keeps oxide-core's C functions (oxide_send, oxide_poll, ...) in this library.
pub use oxide_core;

/// Separates the arguments in the string the app passes (ASCII unit separator).
const SEPARATOR: char = '\u{1f}';

unsafe extern "C" {
    /// The app's: the title screen appeared (true) or went (false). Called on the main thread.
    fn cryoxide_title_changed(at_title: bool);
}

fn title_changed(at_title: bool) {
    // SAFETY: the app defines this function, which takes a bool and returns nothing.
    unsafe { cryoxide_title_changed(at_title) }
}

/// A C string from the app as text; null is empty.
fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: the app passes NUL-terminated strings.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Starts the game with `args`: its command-line arguments joined by U+001F
/// (`--resources`, `--game-dir`, `--home`, `--render-distance`, ...).
///
/// # Safety
/// `args` is a NUL-terminated UTF-8 string, or null for no arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_horizon_main(args: *const c_char) -> i32 {
    let joined = text(args);
    debug_assert!(joined.split(SEPARATOR).all(|a| !a.is_empty() || joined.is_empty()));
    // The game's startup reads them from here on iPhone (horizon/apply.sh, change 7),
    // where a process can't be given new command-line arguments.
    // SAFETY: called once at startup, before the game starts any thread.
    unsafe { std::env::set_var("CRYOXIDE_HORIZON_ARGS", joined) };
    #[cfg(target_os = "ios")]
    bridge::on_title(title_changed);
    #[cfg(not(target_os = "ios"))]
    let _ = title_changed;
    // Signed in already (the app restores the sign-in before starting the game).
    account_changed();
    horizon_game::run_main(horizon_game::main);
    0
}

/// Plays the world in `saves/<folder>`.
///
/// # Safety
/// `folder` is a NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_open_world(folder: *const c_char) {
    #[cfg(target_os = "ios")]
    bridge::push(LauncherRequest::OpenWorld { folder: text(folder) });
    #[cfg(not(target_os = "ios"))]
    let _ = folder;
}

/// Makes a new world called `name` in `saves` (a free folder named after it) and plays it.
/// `seed` is a number, or words (turned into a number as Minecraft does), or empty for a
/// random one. Returns the folder's name, to free with [`cryoxide_free`].
///
/// # Safety
/// `saves`, `name` and `seed` are NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_create_world(
    saves: *const c_char,
    name: *const c_char,
    seed: *const c_char,
    creative: bool,
) -> *mut c_char {
    let name = text(name);
    let name = if name.trim().is_empty() { "New World".to_owned() } else { name.trim().to_owned() };
    let folder = free_folder(Path::new(&text(saves)), &name);
    let seed = parse_seed(&text(seed));
    #[cfg(target_os = "ios")]
    bridge::push(LauncherRequest::CreateWorld {
        folder: folder.clone(),
        name,
        seed,
        creative,
    });
    #[cfg(not(target_os = "ios"))]
    let _ = (seed, creative);
    CString::new(folder).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Joins the server at `address` (host or host:port) as `name`.
///
/// # Safety
/// `address` and `name` are NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_connect(address: *const c_char, name: *const c_char) {
    #[cfg(target_os = "ios")]
    bridge::push(LauncherRequest::Connect {
        address: text(address),
        name: text(name),
    });
    #[cfg(not(target_os = "ios"))]
    let _ = (address, name);
}

/// The worlds in `saves`, newest first, as JSON:
/// `[{"folder", "name", "game_mode", "hardcore", "modified", "version", "corrupted"}]`
/// (`game_mode` 0 survival, 1 creative, 2 adventure, 3 spectator; `modified` in seconds
/// since 1970). Free with [`cryoxide_free`].
///
/// # Safety
/// `saves` is a NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_list_worlds(saves: *const c_char) -> *mut c_char {
    let mut worlds = horizon_client::title::list_worlds(Path::new(&text(saves)));
    worlds.sort_by(|a, b| b.modified.cmp(&a.modified));
    let list: Vec<serde_json::Value> = worlds
        .iter()
        .map(|w| {
            serde_json::json!({
                "folder": w.folder,
                "name": w.name,
                "game_mode": w.game_mode,
                "hardcore": w.hardcore,
                "modified": w.modified.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                "version": w.version,
                "corrupted": w.corrupted,
            })
        })
        .collect();
    CString::new(serde_json::Value::Array(list).to_string()).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Whether the game is at its title screen (no world open).
#[unsafe(no_mangle)]
pub extern "C" fn cryoxide_at_title() -> bool {
    #[cfg(target_os = "ios")]
    return bridge::at_title();
    #[cfg(not(target_os = "ios"))]
    false
}

/// The launcher's sign-in changed (signed in, refreshed or signed out): the game
/// joins servers with the account from now on.
#[unsafe(no_mangle)]
pub extern "C" fn cryoxide_account_changed() {
    account_changed();
}

fn account_changed() {
    match oxide_core::account_session() {
        Some((name, uuid, token)) if !token.is_empty() => {
            horizon_client::auth::set_current(horizon_client::auth::AuthSession::new(&name, uuid, &token));
            // The chat key pair, ready before the next join.
            horizon_client::auth::prepare_chat_keys(true);
        }
        _ => horizon_client::auth::clear_current(),
    }
}

/// Frees a string this library returned.
///
/// # Safety
/// `p` came from this library and isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_free(p: *mut c_char) {
    if !p.is_null() {
        // SAFETY: made by CString::into_raw above.
        drop(unsafe { CString::from_raw(p) });
    }
}

/// A folder name in `saves` for a world called `name`: Minecraft's rule (characters a
/// file name can't hold become `_`), then ` (2)`, ` (3)`, ... until it's free.
fn free_folder(saves: &Path, name: &str) -> String {
    let mut base: String = name
        .chars()
        .map(|c| if "/\\:*?\"<>|.\n\r\t".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    if base.trim().is_empty() {
        base = "World".to_owned();
    }
    let mut folder = base.clone();
    let mut n = 2;
    while saves.join(&folder).exists() {
        folder = format!("{base} ({n})");
        n += 1;
    }
    folder
}

/// A seed as Minecraft reads the box: a whole number as it is, other words through
/// Java's `String.hashCode`, empty for a random seed.
fn parse_seed(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(n) = text.parse::<i64>() {
        return Some(n);
    }
    let hash = text
        .encode_utf16()
        .fold(0i32, |h, unit| h.wrapping_mul(31).wrapping_add(i32::from(unit)));
    Some(i64::from(hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_read_like_minecraft() {
        assert_eq!(parse_seed(""), None);
        assert_eq!(parse_seed("  42 "), Some(42));
        assert_eq!(parse_seed("-7"), Some(-7));
        // Java: "hello".hashCode() == 99162322
        assert_eq!(parse_seed("hello"), Some(99162322));
    }
}
