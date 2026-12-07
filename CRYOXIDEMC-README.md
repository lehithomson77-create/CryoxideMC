# Horizon source used by CryoxideMC

This branch holds the source of Horizon (https://github.com/horizon-rust/horizon),
a Rust rewrite of Minecraft: Java Edition 26.3, as received by Frost Studios on
6 December 2026 (the horizon-main snapshot of that day). It is unmodified except
that docs/media, benchmarks, launcher, Horizon's own CI workflows (.github) and
the project's AI-assistant notes were left out.

Licence: GNU LGPL-3.0-or-later (see LICENSE); code merged before Horizon moved
from MIT stays available under the MIT licence (LICENSES/MIT.txt). Dependencies
keep their own licences (THIRD_PARTY_NOTICES.md).

CryoxideMC's changes to it live in the main branch's horizon/ folder
(horizon/apply.sh) and are applied at build time.
