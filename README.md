<img src="branding/icon-1024.png" width="128" alt="CryoxideMC icon">

# CryoxideMC

A Minecraft: Java Edition client for iPhone and iPad, written in Rust, by
Frost Studios. No Java and no JIT: the engine is compiled ahead of time like
any App Store app. (It used to be called OxideMC.)

Website: [froststudios.org](https://froststudios.org)

**Not an official Minecraft product. Not approved by or associated with
Mojang or Microsoft.** CryoxideMC contains none of Mojang's files: textures,
sounds and game data are downloaded from Mojang for the account that owns
the game.

## What it does

- Joins Java Edition servers running Minecraft **26.3** (protocol 777)
- Singleplayer survival and creative worlds with the Overworld, the Nether
  and the End, structures, mobs, crafting, furnaces and the loom
- Touch controls you can rearrange, plus game controllers and keyboard and
  mouse
- Microsoft sign-in, skins, Xbox and CryoxideMC friends
- World import, export and backups through the Files app
- A landscape launcher with Play, Servers, Friends and Account tabs; ads
  only on the launcher, never in game

## Install

Every push to `main` builds an unsigned `CryoxideMC.ipa` and publishes it as
a [GitHub release](https://github.com/lehithomson77-create/OxideMC/releases/latest).
Install it with a sideloading app such as AltStore, SideStore or Sideloadly.

## Layout

```
oxide-core/          Rust engine (protocol, sign-in, world, game)
OxideMC/             SwiftUI app and Metal renderer
  Licenses/          licence texts shown in Settings › Licences
friends-service/     the optional friends service (Cloudflare Worker)
docs/                the website (froststudios.org, GitHub Pages)
project.yml          XcodeGen project
scripts/             build helpers
```

## Building

On a Mac: install Rust, Xcode and `brew install xcodegen`, then
`xcodegen generate` and open `OxideMC.xcodeproj`.

## Settings

Everything you'd change lives in `OxideMC/Config.swift`:

- `microsoftClientID`: your Azure app's client ID, once Microsoft approves
  it for Minecraft services.
- AdMob IDs (also set `GADApplicationIdentifier` in `project.yml`). Debug
  builds use Google's test ads; Release builds can too, through the hidden
  ad check (tap the logo in Settings › About five times).

Never tap your own ads: AdMob bans accounts for invalid clicks.

## Licence

Copyright © 2026 Frost Studios.

CryoxideMC is free software under the
[GNU Affero General Public License, version 3 or later](LICENSE), with an
[extra permission](LICENSE-EXCEPTION.txt) to combine it with the Google Mobile
Ads SDK and Apple's frameworks. Libraries it uses keep their own licences.
