#!/bin/sh
# Applies CryoxideMC's changes to a Horizon checkout. Usage: horizon/apply.sh path/to/horizon
set -eu
H="$1"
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

# 8. CryoxideMC's own crate, the static library the app links, in the workspace.
here=$(cd "$(dirname "$0")" && pwd)
rm -rf "$H/crates/cryoxide-horizon"
cp -R "$here/cryoxide-horizon" "$H/crates/cryoxide-horizon"
grep -q '"crates/cryoxide-horizon"' "$H/Cargo.toml" || perl -0pi -e 's|members = \[\n|members = [\n    "crates/cryoxide-horizon",\n|' "$H/Cargo.toml"
grep -q '"crates/cryoxide-horizon"' "$H/Cargo.toml" || { echo "apply.sh: couldn't add cryoxide-horizon to the workspace" >&2; exit 1; }

echo "CryoxideMC changes applied to $H"
