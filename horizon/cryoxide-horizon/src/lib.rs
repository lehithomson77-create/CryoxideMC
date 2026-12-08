//! CryoxideMC: the iPhone app's door into Horizon. The app calls [`cryoxide_horizon_main`]
//! from its main thread; Horizon's window (winit) then becomes the app and that call
//! doesn't return. The app tells Horizon who is signed in with [`cryoxide_set_account`].
//!
//! Copyright (C) 2026 Frost Studios. GNU AGPL v3 or later, with the extra permission in
//! LICENSE-EXCEPTION.txt. Horizon itself is GNU LGPL v3 or later.

use std::ffi::{CStr, c_char};

unsafe extern "C" {
    /// The app's: Horizon's title screen appeared (true) or went (false). Main thread.
    fn cryoxide_title_changed(at_title: bool);
}

#[cfg(target_os = "ios")]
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

/// Starts Horizon with `args`: its command-line arguments joined by U+001F (the ASCII
/// unit separator)
/// (`--resources`, `--game-dir`, `--home`, ...). Doesn't return while the game runs.
///
/// # Safety
/// `args` is a NUL-terminated UTF-8 string, or null for no arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_horizon_main(args: *const c_char) -> i32 {
    let joined = text(args);
    debug_assert!(!joined.contains('\0'));
    // Horizon's startup reads them from here on iPhone (horizon/apply.sh, change 7),
    // where a process can't be given new command-line arguments.
    // SAFETY: called once at startup, before Horizon starts any thread.
    unsafe { std::env::set_var("CRYOXIDE_HORIZON_ARGS", joined) };
    #[cfg(target_os = "ios")]
    horizon_client::game::cryoxide::on_title(title_changed);
    horizon_game::run_main(horizon_game::main);
    0
}

/// The launcher's Start: Horizon opens its window and loads the game (it waits until then).
#[unsafe(no_mangle)]
pub extern "C" fn cryoxide_start() {
    #[cfg(target_os = "ios")]
    horizon_client::game::cryoxide::start();
}

/// Whether Horizon is at its title screen.
#[unsafe(no_mangle)]
pub extern "C" fn cryoxide_at_title() -> bool {
    #[cfg(target_os = "ios")]
    return horizon_client::game::cryoxide::at_title();
    #[cfg(not(target_os = "ios"))]
    false
}

/// The player signed in: Horizon joins servers as `name` (UUID as 32 hex digits, with or
/// without dashes) with the Minecraft access token `token`. Returns false if they
/// don't read.
///
/// # Safety
/// The arguments are NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_set_account(
    name: *const c_char,
    uuid: *const c_char,
    token: *const c_char,
) -> bool {
    let Ok(uuid) = u128::from_str_radix(&text(uuid).replace('-', ""), 16) else {
        return false;
    };
    let (name, token) = (text(name), text(token));
    if name.is_empty() || token.is_empty() {
        return false;
    }
    horizon_client::auth::set_current(horizon_client::auth::AuthSession::new(&name, uuid, &token));
    // The chat key pair, ready before the next join.
    horizon_client::auth::prepare_chat_keys(true);
    true
}

/// The player signed out.
#[unsafe(no_mangle)]
pub extern "C" fn cryoxide_clear_account() {
    horizon_client::auth::clear_current();
}
