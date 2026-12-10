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

/// What the setup reports to the app: a log line, the fraction done, or the error that ended it.
pub type PrepareListener = extern "C" fn(kind: i32, fraction: f32, text: *const c_char);
const PREPARE_LINE: i32 = 0;
const PREPARE_FRACTION: i32 = 1;
const PREPARE_ERROR: i32 = 2;

/// First-launch setup: Horizon's preparer makes the game files in `output` from the player's
/// own Minecraft, downloaded from Mojang into `minecraft` (the official launcher's layout) and
/// `server_jar`. `root` is the preparer's folder (research-lock.json, the exporters' sources and
/// compiled classes, CryoxideMC's Java host); `host_jar` holds the host; `max_heap_mb` caps
/// Java's memory. Blocks until done (call it off the main thread); `listener` hears progress.
/// Returns true when the game files are complete.
///
/// # Safety
/// The strings are NUL-terminated UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cryoxide_prepare(
    root: *const c_char,
    minecraft: *const c_char,
    server_jar: *const c_char,
    output: *const c_char,
    host_jar: *const c_char,
    temp: *const c_char,
    max_heap_mb: i32,
    listener: PrepareListener,
) -> bool {
    let say = |kind: i32, fraction: f32, line: &str| {
        let line = std::ffi::CString::new(line.replace('\0', " ")).unwrap_or_default();
        listener(kind, fraction, line.as_ptr());
    };
    let (root, minecraft, output) = (
        std::path::PathBuf::from(text(root)),
        std::path::PathBuf::from(text(minecraft)),
        std::path::PathBuf::from(text(output)),
    );
    #[cfg(target_os = "ios")]
    {
        let hs_err = output
            .parent()
            .unwrap_or(root.as_path())
            .join("logs")
            .join("hs_err.log");
        horizon_prepare::jvm_ios::configure(
            &text(host_jar),
            vec![
                format!("-Xmx{}m", max_heap_mb.max(512)),
                format!("-Djava.io.tmpdir={}", text(temp)),
                format!("-Duser.home={}", root.display()),
                format!("-XX:ErrorFile={}", hs_err.display()),
            ],
        );
    }
    #[cfg(not(target_os = "ios"))]
    let _ = (host_jar, temp, max_heap_mb);
    // One step at a time: the steps share one Java VM, and a phone's memory.
    // SAFETY: set before the preparer starts any thread.
    unsafe { std::env::set_var("HORIZON_PREPARE_JOBS", "1") };
    let options = horizon_prepare::Options {
        root: root.clone(),
        import: true,
        minecraft_dir: Some(minecraft.clone()),
        server_jar: Some(std::path::PathBuf::from(text(server_jar))),
        java_home: None,
        inputs: Default::default(),
        output: Some(output.clone()),
    };
    let log = |line: &str| say(PREPARE_LINE, 0.0, line);
    // The sounds are the last tenth, as the preparer's own --complete counts them.
    let progress = |fraction: f32| say(PREPARE_FRACTION, fraction * 0.9, "");
    let result = horizon_prepare::prepare_with_progress(&options, &log, &progress)
        .and_then(|resources| {
            log("Copying the sounds");
            horizon_prepare::add_assets(
                "sounds",
                &root,
                Some(resources.as_path()),
                Some(minecraft.as_path()),
                &options.inputs,
                &log,
            )?;
            let lacking = horizon_prepare::check(&root, &resources)?;
            if lacking.is_empty() {
                Ok(resources)
            } else {
                Err(format!("the game files aren't complete: {}", lacking.join("; ")))
            }
        });
    match result {
        Ok(_) => {
            say(PREPARE_FRACTION, 1.0, "");
            true
        }
        Err(e) => {
            say(PREPARE_ERROR, 0.0, &e);
            false
        }
    }
}
