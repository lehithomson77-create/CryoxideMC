# Horizon in CryoxideMC

CryoxideMC is moving its engine to [Horizon](https://github.com/horizon-rust/horizon),
a Rust rewrite of Minecraft: Java Edition 26.3 (GNU LGPL-3.0-or-later; older
code MIT). This folder holds what CryoxideMC changes in it and the scripts that
fetch and patch it. Horizon's own code is not copied into this repository: CI
fetches it at the pinned commit below.

- **Pinned commit:** `11cd443` (the Horizon nightly of 6 December 2026, the one
  used to prepare the game files on the PC, so the prepared files match).
- **Build:** the plain game, `--no-default-features --features audio,controllers`
  (no Horizon extras: no official server in the list, no heartbeat, no
  cosmetics, no Discord), as docs/forking.md in Horizon describes.
- **Sign-in:** CryoxideMC's own. Horizon's Azure client ID is never used.

## Changes CryoxideMC makes (apply.sh)

1. The title screen's version line reads `CryoxideMC 26.3 (Rust)` instead of
   `Horizon 26.3 (Rust)`.

Each change keeps Horizon's licence; changed Horizon files stay LGPL and their
changes are published here.
