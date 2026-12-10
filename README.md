<img src="branding/icon-1024.png" width="128" alt="CryoxideMC icon">

# CryoxideMC

[Horizon](https://github.com/horizon-rust/horizon), a Rust rewrite of Minecraft:
Java Edition 26.3, on iPhone and iPad, by Frost Studios. No Java and no JIT: the
game is compiled ahead of time like any App Store app.

Website: [froststudios.org](https://froststudios.org)

**Not an official Minecraft product. Not approved by or associated with Mojang or
Microsoft.** CryoxideMC contains none of Mojang's files: the game files are
prepared on your own PC from the copy of the game you own.

## Install

Every push to `main` builds an unsigned `CryoxideMC.ipa` and publishes it as a
[GitHub release](https://github.com/lehithomson77-create/CryoxideMC/releases/latest).
Install it with a sideloading app such as AltStore, SideStore or Sideloadly.

The game files: install Horizon's launcher on a PC, sign in and let it prepare
Minecraft 26.3, then copy its `26.3` folder (in
`%APPDATA%\horizon-launcher\versions\<version>\.local\horizon-client`) into
**On My iPhone › CryoxideMC** with the Files app.

## What's here

```
horizon/apply.sh         CryoxideMC's changes to Horizon for iPhone (listed in horizon/README.md)
horizon/files/           a file the changes add to Horizon
horizon/cryoxide-horizon the static library the app links (starts Horizon, passes the account)
app/                     the iPhone app: starts Horizon behind a small launcher (Start, Microsoft sign-in, settings, the ad)
docs/                    the website (froststudios.org)
friends-service/         the friends service (Cloudflare Worker)
```

Horizon's own source is on the `horizon-src` branch, unmodified. CI checks it out,
applies `horizon/apply.sh` and builds it (`.github/workflows/build-ipa.yml`).

## Licence

CryoxideMC's own code: copyright © 2026 Frost Studios, free software under the
[GNU Affero General Public License, version 3 or later](LICENSE), with an
[extra permission](LICENSE-EXCEPTION.txt) to combine it with the Google Mobile Ads
SDK and Apple's frameworks.

Horizon is under the GNU Lesser General Public License, version 3 or later (older
parts MIT); its licence and notices are on the `horizon-src` branch and in the
app's Licences screen.
