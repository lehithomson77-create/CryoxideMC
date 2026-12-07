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
2. iPhone is handled like Android where Horizon already has an Android path:
   no system clipboard crate, none of winit's desktop keyboard extensions.
3. Apple gates (`target_vendor = "apple"`) instead of Mac-only ones for HDR
   metadata and the renderer's Vulkan-only device setup.
4. No OpenGL fallback on Apple systems (Metal only).
5. The Xbox controller's Bluetooth output helpers (hidapi) are left out on iPhone.

## Status

- 7 Dec 2026: `horizon-client` (the plain game) type-checks for
  `aarch64-apple-ios` with these changes (the "Horizon iOS probe" workflow).
- Next: a static library CryoxideMC links, with Horizon's winit app as the
  app's main loop and the SwiftUI launcher shown over it; no subprocesses
  (iOS can't start them); game and prepared files in the app's Documents;
  sign-in tokens passed from the app; touch controls mapped onto Horizon's
  input.

Each change keeps Horizon's licence; changed Horizon files stay LGPL and their
changes are published here.
