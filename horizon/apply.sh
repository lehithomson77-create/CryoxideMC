#!/bin/sh
# Applies CryoxideMC's changes to a Horizon checkout. Usage: horizon/apply.sh path/to/horizon
set -eu
H="$1"
draw="$H/crates/horizon-client/src/title/draw.rs"
# 1. The title screen's version line.
perl -0pi -e 's/format!\("Horizon \{\} \(Rust\)"/format!("CryoxideMC {} (Rust)"/' "$draw"
grep -q 'format!("CryoxideMC {} (Rust)"' "$draw" || { echo "apply.sh: the version line in $draw has changed; update apply.sh" >&2; exit 1; }
echo "CryoxideMC changes applied to $H"
