#!/bin/sh
# Applies CryoxideMC's changes to a Horizon checkout. Usage: horizon/apply.sh path/to/horizon
set -eu
H="$1"
draw="$H/crates/horizon-client/src/title/draw.rs"
# 1. The title screen's version line.
perl -0pi -e 's/format!\("Horizon \{\} \(Rust\)"/format!("CryoxideMC {} (Rust)"/' "$draw"
grep -q 'format!("CryoxideMC {} (Rust)"' "$draw" || { echo "apply.sh: the version line in $draw has changed; update apply.sh" >&2; exit 1; }

# 2. iPhone has no system clipboard crate (arboard): treat it like Android, which
#    keeps copied text inside the game. (Later: UIPasteboard through the app.)
for f in "$H/crates/horizon-client-input/Cargo.toml" "$H/crates/horizon-client-input/src/clipboard.rs"; do
  perl -pi -e 's/(?<!any\()target_os = "android"(?!, target_os = "ios")/any(target_os = "android", target_os = "ios")/g' "$f"
done
grep -q 'any(target_os = "android", target_os = "ios")' "$H/crates/horizon-client-input/Cargo.toml" || { echo "apply.sh: clipboard gate not found" >&2; exit 1; }

echo "CryoxideMC changes applied to $H"
