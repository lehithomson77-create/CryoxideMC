# Horizon in CryoxideMC

CryoxideMC is moving its engine to [Horizon](https://github.com/horizon-rust/horizon),
a Rust rewrite of Minecraft: Java Edition 26.3 (GNU LGPL-3.0-or-later; older
code MIT). This folder holds what CryoxideMC changes in it and the scripts that
fetch and patch it. Horizon's source is kept unmodified on the separate
`horizon-src` branch (the snapshot of 6 December 2026, the same day as the
nightly `11cd443` used to prepare the game files on the PC; both use prepared
file format 5). CI checks it out and applies the changes below.
- **Build:** the plain game, `--no-default-features --features audio,controllers`
  (no Horizon extras: no official server in the list, no heartbeat, no
  cosmetics, no Discord), as docs/forking.md in Horizon describes.
- **Sign-in:** CryoxideMC's own. Horizon's Azure client ID is never used.

## Changes CryoxideMC makes (apply.sh)

1. The title screen's version line reads `CryoxideMC 26.3 (Rust)` instead of
   `Horizon 26.3 (Rust)`.

Each change keeps Horizon's licence; changed Horizon files stay LGPL and their
changes are published here.
