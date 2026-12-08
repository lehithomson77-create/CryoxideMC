#!/bin/sh
# Applies CryoxideMC's changes to a Horizon checkout. Usage: horizon/apply.sh path/to/horizon
set -eu
H="$1"
here=$(cd "$(dirname "$0")" && pwd)
draw="$H/crates/horizon-client/src/title/draw.rs"
# 1. The title screen's version line.
perl -0pi -e 's/format!\("Horizon \{\} \(Rust\)"/format!("CryoxideMC {} (Rust)"/' "$draw"
grep -q 'format!("CryoxideMC {} (Rust)"' "$draw" || { echo "apply.sh: the version line in $draw has changed; update apply.sh" >&2; exit 1; }

# like_android FILE...: where Horizon already handles Android (no system clipboard
# crate, no winit keyboard extensions), handle iPhone the same way.
like_android() {
  for f in "$@"; do
    perl -pi -e 's/(?<!any\()target_os = "android"(?!, target_os = "ios")/any(target_os = "android", target_os = "ios")/g' "$f"
    grep -q 'any(target_os = "android", target_os = "ios")' "$f" || { echo "apply.sh: no Android gate in $f any more" >&2; exit 1; }
  done
}
# like_mac FILE...: where Horizon handles macOS for Apple's graphics (Metal, no
# Vulkan HDR metadata, no OpenGL fallback), handle every Apple system.
like_mac() {
  for f in "$@"; do
    # Only #[cfg] attributes and Cargo target tables: cfg!() checks pick the
    # Mac's keyboard names and window rules, which stay the Mac's.
    perl -pi -e 's/target_os = "macos"/target_vendor = "apple"/g if /#\[cfg|^\[target\./' "$f"
  done
}

# 2. iPhone has no system clipboard crate (arboard) and none of winit's
#    desktop keyboard extensions: treat it like Android. (Later: UIPasteboard.)
like_android \
  "$H/crates/horizon-client-input/Cargo.toml" \
  "$H/crates/horizon-client-input/src/clipboard.rs" \
  "$H/crates/horizon-client-input/src/keybinds.rs" \
  "$H/crates/horizon-client/src/game/runtime/window_handler.rs"

# 3. HDR metadata is a Vulkan call; on Apple systems it's skipped, as on the Mac.
like_mac "$H/crates/horizon-hdr/Cargo.toml" "$H/crates/horizon-hdr/src/lib.rs"

# 3b. The renderer opens its device through horizon-hdr only for Vulkan, and reads
#     the screen's HDR the Apple way, on every Apple system.
like_mac \
  "$H/crates/horizon-client-render/src/gfx/surface_setup.rs" \
  "$H/crates/horizon-client-render/src/gfx/device.rs" \
  "$H/crates/horizon-client-render/src/gfx.rs"

# 4. No OpenGL fallback on iPhone (wgpu's GL backend doesn't run there): only
#    the Mac's line becomes every Apple system's.
perl -pi -e "s/\[target.'cfg\(not\(target_os = \"macos\"\)\)'.dependencies\]/[target.'cfg(not(target_vendor = \"apple\"))'.dependencies]/" "$H/crates/horizon-client/Cargo.toml"
grep -q "cfg(not(target_vendor = \"apple\"))" "$H/crates/horizon-client/Cargo.toml" || { echo "apply.sh: OpenGL gate not found" >&2; exit 1; }

# 5. The Xbox controller's Bluetooth output goes through hidapi, which isn't
#    built for iPhone: those helpers are left out there, like the rest of the file.
dev="$H/crates/horizon-dualsense/src/xbox/device.rs"
perl -0pi -e 's/\n(fn write_bluetooth\()/\n#[cfg(not(target_os = "ios"))]\n$1/g; s/\n(fn log_open\()/\n#[cfg(not(target_os = "ios"))]\n$1/' "$dev"
[ "$(grep -c '^#\[cfg(not(target_os = "ios"))\]$' "$dev")" -ge 3 ] || { echo "apply.sh: xbox device gates not added" >&2; exit 1; }

# 6. iOS gives the main thread a fixed 1 MiB stack, which no link setting
#    changes. Horizon wants 136 MiB there only for mods (WebAssembly guests),
#    and CryoxideMC runs none yet, so the check is skipped on iPhone.
gs="$H/crates/horizon-guest-stack/src/lib.rs"
grep -q 'cfg(target_os = "ios")\]' "$gs" || perl -0pi -e 's|(fn prepare\(\) -> std::io::Result<\(\)> \{\n    // Executable link settings reserve the same stack on Windows and macOS.\n)|$1    #[cfg(target_os = "ios")]\n    return Ok(());\n|' "$gs"
grep -q 'cfg(target_os = "ios")\]' "$gs" || { echo "apply.sh: guest stack check not found" >&2; exit 1; }

# 7. A process on iPhone can't be given command-line arguments, so the app puts
#    them in CRYOXIDE_HORIZON_ARGS (separated by U+001F) and startup adds them.
en="$H/crates/horizon-client/src/entry.rs"
grep -q CRYOXIDE_HORIZON_ARGS "$en" || perl -0pi -e 's|(        command.args\(std::env::args_os\(\).skip\(1\)\);\n)|$1        #[cfg(target_os = "ios")]\n        if let Some(extra) = std::env::var_os("CRYOXIDE_HORIZON_ARGS") {\n            command.args(extra.to_string_lossy().split(\x27\\u{1f}\x27).filter(\|a\| !a.is_empty()));\n        }\n|' "$en"
grep -q CRYOXIDE_HORIZON_ARGS "$en" || { echo "apply.sh: startup arguments line not found" >&2; exit 1; }

# 9. The signed-in account can change while the game runs (the player signs in or
#    out from the app's account button on the title screen), so it's held in a
#    lock, not set once.
au="$H/crates/horizon-client-render/src/auth.rs"
grep -q 'pub fn clear_current' "$au" || perl -0pi -e 's|static CURRENT: OnceLock<Arc<AuthSession>> = OnceLock::new\(\);\n\n/// The account this game was started with \(set once at start\).\npub fn set_current\(session: AuthSession\) \{\n    let _ = CURRENT.set\(Arc::new\(session\)\);\n\}\npub fn current\(\) -> Option<Arc<AuthSession>> \{\n    CURRENT.get\(\).cloned\(\)\n\}|static CURRENT: std::sync::RwLock<Option<Arc<AuthSession>>> = std::sync::RwLock::new(None);\n\n/// The account in use: set at start, and again when the player signs in or out in\n/// CryoxideMC\x27s launcher.\npub fn set_current(session: AuthSession) {\n    if let Ok(mut current) = CURRENT.write() {\n        *current = Some(Arc::new(session));\n    }\n}\n/// Signed out: no account.\npub fn clear_current() {\n    if let Ok(mut current) = CURRENT.write() {\n        *current = None;\n    }\n}\npub fn current() -> Option<Arc<AuthSession>> {\n    CURRENT.read().ok().and_then(\|current\| current.clone())\n}|' "$au"
grep -q 'pub fn clear_current' "$au" || { echo "apply.sh: the account store in auth.rs has changed" >&2; exit 1; }
[ "$(grep -c 'OnceLock' "$au")" = 1 ] && perl -pi -e 's/sync::\{Arc, Mutex, OnceLock\},/sync::{Arc, Mutex},/' "$au"

# 10. The title-screen signal (the app shows its ad there only): one game module,
#     run each idle step on iPhone.
cp "$here/files/cryoxide.rs" "$H/crates/horizon-client/src/game/runtime/cryoxide.rs"
wh="$H/crates/horizon-client/src/game/runtime/window_handler.rs"
grep -q 'cryoxide_poll' "$wh" || perl -0pi -e 's|(    fn about_to_wait\(&mut self, event_loop: &ActiveEventLoop\) \{\n)(        self.idle\(event_loop\);\n)|$1        #[cfg(target_os = "ios")]\n        self.cryoxide_poll();\n$2|' "$wh"
grep -q 'cryoxide_poll' "$wh" || { echo "apply.sh: about_to_wait has changed" >&2; exit 1; }

# 11. Touches work Horizon's screens as a mouse does: a touch moves the pointer
#     there and presses, lifting the finger releases. (In-game touch controls are
#     still to come.)
grep -q 'WindowEvent::Touch(touch)' "$wh" || perl -0pi -e 's|(    fn window_event\(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent\) \{\n)|$1        #[cfg(target_os = "ios")]\n        if let WindowEvent::Touch(touch) = &event {\n            let (device_id, position) = (touch.device_id, touch.location);\n            let moved = WindowEvent::CursorMoved { device_id, position };\n            let press = \|state\| WindowEvent::MouseInput {\n                device_id,\n                state,\n                button: winit::event::MouseButton::Left,\n            };\n            match touch.phase {\n                winit::event::TouchPhase::Started => {\n                    self.window_event(event_loop, id, moved);\n                    self.window_event(event_loop, id, press(winit::event::ElementState::Pressed));\n                }\n                winit::event::TouchPhase::Moved => self.window_event(event_loop, id, moved),\n                winit::event::TouchPhase::Ended \| winit::event::TouchPhase::Cancelled => {\n                    self.window_event(event_loop, id, moved);\n                    self.window_event(event_loop, id, press(winit::event::ElementState::Released));\n                }\n            }\n            return;\n        }\n|' "$wh"
grep -q 'WindowEvent::Touch(touch)' "$wh" || { echo "apply.sh: window_event has changed" >&2; exit 1; }

# 12. Nothing starts until the launcher's Start: the resource loader waits for it, and
#     the loading screen opens no window (the app's launcher is on screen) until then.
sm="$H/crates/horizon-client/src/game/interface/startup_menu.rs"
grep -q 'cryoxide::wait_for_start' "$sm" || perl -0pi -e 's#(        \.name\("resource-loader"\.into\(\)\)\n        \.spawn\(move \|\| \{\n)#$1            \#[cfg(target_os = "ios")]\n            super::cryoxide::wait_for_start();\n#' "$sm"
grep -q 'cryoxide::wait_for_start' "$sm" || { echo "apply.sh: spawn_loader has changed" >&2; exit 1; }
ls="$H/crates/horizon-client/src/game/runtime/loading_screen.rs"
grep -q 'cryoxide::started' "$ls" || perl -0pi -e 's|(    pub\(super\) fn resumed\(&mut self, event_loop: &ActiveEventLoop\) \{\n        if self\.window\.is_some\(\) \{\n            return;\n        \}\n)|$1        #[cfg(target_os = "ios")]\n        if !super::cryoxide::started() {\n            return;\n        }\n|' "$ls"
grep -q 'cryoxide_waiting' "$ls" || perl -0pi -e 's|(            App::Loading\(loading\) => \{\n)(                loading\.about_to_wait\(event_loop\);\n)|$1                // cryoxide_waiting: on iPhone, check for Start ten times a second, then open\n                // the window that resumed skipped.\n                #[cfg(target_os = "ios")]\n                {\n                    if !super::cryoxide::started() {\n                        event_loop.set_control_flow(ControlFlow::WaitUntil(\n                            Instant::now() + Duration::from_millis(100),\n                        ));\n                        return;\n                    }\n                    if loading.window.is_none() {\n                        loading.resumed(event_loop);\n                    }\n                }\n$2|' "$ls"
[ "$(grep -c 'cryoxide::started' "$ls")" -ge 2 ] || { echo "apply.sh: the loading screen has changed" >&2; exit 1; }

# 13. Setup on iPhone with no PC: Horizon's preparer runs inside the app. iPhone apps can't
#     start programs, so its `java` processes and exporter worker JVMs become calls into the
#     app's one Java VM (OpenJDK Mobile, Zero interpreter, no JIT): jvm_ios.rs and
#     worker_ios.rs. The data generator runs from the extracted server jar with an absolute
#     output folder, as the process's working directory can't follow each step.
hp="$H/crates/horizon-prepare/src"
cp "$here/files/jvm_ios.rs" "$hp/jvm_ios.rs"
cp "$here/files/worker_ios.rs" "$hp/worker_ios.rs"
grep -q 'worker_ios.rs' "$hp/lib.rs" || perl -0pi -e 's|\nmod worker;\n|\n#[cfg(not(target_os = "ios"))]\nmod worker;\n#[cfg(target_os = "ios")]\n#[path = "worker_ios.rs"]\nmod worker;\n#[cfg(target_os = "ios")]\npub mod jvm_ios;\n|' "$hp/lib.rs"
grep -q 'worker_ios.rs' "$hp/lib.rs" || { echo "apply.sh: horizon-prepare's modules have changed" >&2; exit 1; }
grep -q 'jvm_ios::jdk' "$hp/java.rs" || perl -0pi -e 's|(fn find_tools\(major: i64, more: &\[PathBuf\], compiler: bool\) -> Result<Jdk, String> \{\n)|$1    #[cfg(target_os = "ios")]\n    return crate::jvm_ios::jdk(compiler);\n|' "$hp/java.rs"
grep -q 'jvm_ios::java' "$hp/java.rs" || perl -0pi -e 's|(    pub fn java\(&self, args: &\[String\], cwd: Option<&Path>, log: &fs::File\) -> Result<\(\), String> \{\n)|$1        #[cfg(target_os = "ios")]\n        return crate::jvm_ios::java(args, cwd, log);\n|' "$hp/java.rs"
[ "$(grep -c 'jvm_ios::' "$hp/java.rs")" = 2 ] || { echo "apply.sh: horizon-prepare's java.rs has changed" >&2; exit 1; }
grep -q 'server_from_client || cfg!(target_os = "ios")' "$hp/lib.rs" || perl -0pi -e 's#(            let args = if run\.server_from_client) \{\n(                vec!\[\n                    "-cp"\.into\(\),\n                    run\.server_classpath\.clone\(\),\n                    "net\.minecraft\.data\.Main"\.into\(\),\n                    "--reports"\.into\(\),\n                    "--output"\.into\(\),\n)                    "out"\.into\(\),#$1 || cfg!(target_os = "ios") {\n$2                    arg(&datagen.join("out")),#' "$hp/lib.rs"
grep -q 'server_from_client || cfg!(target_os = "ios")' "$hp/lib.rs" || { echo "apply.sh: the data generator step has changed" >&2; exit 1; }

# 8. CryoxideMC's own crate, the static library the app links, in the workspace.
rm -rf "$H/crates/cryoxide-horizon"
cp -R "$here/cryoxide-horizon" "$H/crates/cryoxide-horizon"
grep -q '"crates/cryoxide-horizon"' "$H/Cargo.toml" || perl -0pi -e 's|members = \[\n|members = [\n    "crates/cryoxide-horizon",\n|' "$H/Cargo.toml"
grep -q '"crates/cryoxide-horizon"' "$H/Cargo.toml" || { echo "apply.sh: couldn't add cryoxide-horizon to the workspace" >&2; exit 1; }

echo "CryoxideMC changes applied to $H"
