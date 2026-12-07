//! CryoxideMC's door into Horizon. The iPhone app calls [`cryoxide_horizon_main`]
//! from its main thread with the game's arguments; Horizon's window (winit) then
//! becomes the app and this call does not return while the game runs.
//!
//! Copyright (C) 2026 Frost Studios. GNU AGPL v3 or later, with the extra
//! permission in LICENSE-EXCEPTION.txt. Horizon itself is GNU LGPL v3 or later.

use std::ffi::{CStr, c_char};

/// Separates the arguments in the string the app passes (ASCII unit separator).
const SEPARATOR: char = '\u{1f}';

/// Starts Horizon with `args`: the game's command-line arguments joined by U+001F
/// (`--resources`, `--game-dir`, `--home`, `--session-file`, `--quickPlaySingleplayer`, ...).
///
/// # Safety
/// `args` is a NUL-terminated UTF-8 string, or null for no arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_horizon_main(args: *const c_char) -> i32 {
    let joined = if args.is_null() {
        String::new()
    } else {
        // SAFETY: the caller passes a NUL-terminated string (see above).
        unsafe { CStr::from_ptr(args) }.to_string_lossy().into_owned()
    };
    debug_assert!(joined.split(SEPARATOR).all(|a| !a.contains('\0')));
    // Horizon's startup reads them from here on iPhone (horizon/apply.sh, change 7),
    // where a process can't be given new command-line arguments.
    // SAFETY: called once at startup, before Horizon starts any thread.
    unsafe { std::env::set_var("CRYOXIDE_HORIZON_ARGS", joined) };
    horizon_game::run_main(horizon_game::main);
    0
}
