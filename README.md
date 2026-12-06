<img src="branding/icon-1024.png" width="128" alt="OxideMC icon">

# OxideMC

A Minecraft: Java Edition client for iPhone and iPad, written from scratch in
Rust. No Java and no JIT: the engine is compiled ahead of time like any
App Store app.

**Not an official Minecraft product. Not approved by or associated with
Mojang or Microsoft.**

## Status: step 2 — the world

- The world drawn in 3D with Metal: chunks, block colours, water and glass,
  fog at the edge of view
- Walking, jumping, sneaking, sprinting (double-tap forward), collisions and
  stepping onto slabs, with Minecraft's movement physics
- Bedrock-style touch controls: D-pad with sneak in the middle, jump,
  drag to look, crosshair, hotbar with the inventory button beside it,
  health and hunger, chat, pause menu
- No ads in game; the launcher has a full-width ad bar

Not yet: textures (blocks use flat colours for now), plants and other
non-cube blocks, breaking and placing, the inventory and virtual cursor,
mobs and players, lighting, swimming.

## Step 1 — connect and chat

- Sign in with a Microsoft account (device code at microsoft.com/link), or
  use an offline name for offline-mode servers
- Join servers running Minecraft: Java Edition **26.3** (protocol 777)
- Read and send chat and `/commands`
- Server list, saved sign-in (Keychain), AdMob banner in a corner strip

Not yet: the 3D world, movement, inventory. Chat is sent unsigned, so servers
that enforce secure chat (`enforce-secure-profile=true`) may reject normal
chat messages; commands still work.

## Layout

```
oxide-core/          Rust engine (protocol, encryption, sign-in, connection)
  src/proto/         wire format, NBT, packet ids and packets
  src/auth.rs        Microsoft → Xbox → Minecraft sign-in
  src/session.rs     login, configuration and play phases
  src/lib.rs         the C interface the app calls (JSON in, JSON out)
OxideMC/             SwiftUI app shell + AdMob banner
project.yml          XcodeGen project
scripts/build-rust.sh  builds the engine for Xcode
```

## Building

GitHub Actions builds an unsigned `OxideMC.ipa` on every push to `main`
(Actions tab → latest run → Artifacts). Sign it with your sideloading tool.

On a Mac: install Rust, Xcode and `brew install xcodegen`, then
`xcodegen generate` and open `OxideMC.xcodeproj`.

## Settings

Everything you'd change lives in `OxideMC/Config.swift`:

- `microsoftClientID` — your Azure app's client ID. Minecraft sign-in only
  works once Microsoft approves the app for Minecraft services.
- `adMobAppID` / `bannerAdUnitID` — your AdMob IDs (also set
  `GADApplicationIdentifier` in `project.yml`). Debug builds use Google's
  test ads.

Never tap your own ads: AdMob bans accounts for invalid clicks.

## License

Copyright © 2026 Frost Studios. All rights reserved. See [LICENSE](LICENSE).
