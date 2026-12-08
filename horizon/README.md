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
6. The 136 MiB main-thread stack check (only mods need it) is skipped on iPhone,
   where the main thread's stack is fixed at 1 MiB.
7. The app's arguments come in CRYOXIDE_HORIZON_ARGS (separated by U+001F).
8. CryoxideMC's crate `cryoxide-horizon` joins the workspace: the static library
   the app links (starts Horizon, passes the signed-in account).
9. The signed-in account can change while the game runs (a lock, not set-once),
   for signing in and out from the app's account button.
10. `game/runtime/cryoxide.rs` (horizon/files): the title-screen signal, so the
    app shows its account button and ad on the title screen only.
11. Touches work the menus like a mouse (move, press, release).
12. Nothing starts until the launcher's Start: the resource loader waits, and the
    loading screen opens no window until then.
13. First-launch setup with no PC: horizon-prepare runs in the app. Its `java`
    processes and exporter worker JVMs become calls into the app's one Java VM
    (OpenJDK Mobile's Zero interpreter, no JIT): `jvm_ios.rs` and `worker_ios.rs`
    (horizon/files), with the Java host in horizon/prepare-host. The data generator
    runs from the extracted server jar with an absolute output folder.

## Status

- 7 Dec 2026: CryoxideMC is Horizon. The app (app/) only starts Horizon, signs
  in to Microsoft (Horizon's game has no sign-in of its own; its PC launcher
  does it) and shows the ad and an account button on the title screen.
- 7 Dec 2026: no-PC setup. The app downloads Minecraft from Mojang after Microsoft
  sign-in and runs Horizon's preparer on the phone (Setup.swift). CI builds Java for
  iPhone (scripts/openjdk-ios.sh) and compiles the exporters (scripts/mojang.py,
  then one preparation on Linux); neither ships Mojang's files.
- Next: test on an iPhone, then in-game touch controls.
