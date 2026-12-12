#!/bin/bash
# CryoxideMC: build on your own Mac and run it on your iPhone from Xcode.
#
#   git clone https://github.com/lehithomson77-create/cryoxidemc ~/cryoxidemc
#   cd ~/cryoxidemc && bash scripts/build-local.sh
#
# Does what GitHub's build does (.github/workflows/build-ipa.yml), then opens the project in
# Xcode: pick your Apple ID under Signing & Capabilities, choose your iPhone, press Run.
# The heavy parts GitHub already made (Java for iPhone, the preparer folder) are downloaded
# from its newest successful build. The first run takes a while (Horizon's Rust build);
# later runs only rebuild what changed. Optional: TEAM=<your team ID> sets the signing team.
#
# Copyright (C) 2026 Frost Studios. GNU AGPL v3 or later.
set -euo pipefail
cd "$(dirname "$0")/.."
REPO=lehithomson77-create/cryoxidemc
say() { printf '\n\033[1;33m==> %s\033[0m\n' "$*"; }

say "Tools"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
# Xcode can live outside /Applications (e.g. Downloads) when the account isn't an admin.
if [ -z "${DEVELOPER_DIR:-}" ] && ! xcodebuild -version >/dev/null 2>&1; then
  for x in /Applications/Xcode*.app "$HOME/Applications/Xcode"*.app "$HOME/Downloads/Xcode"*.app; do
    [ -d "$x/Contents/Developer" ] && { export DEVELOPER_DIR="$x/Contents/Developer"; break; }
  done
fi
xcodebuild -version >/dev/null 2>&1 || { echo "Install Xcode from the App Store and open it once first."; exit 1; }
# Homebrew only when XcodeGen or GitHub's tool is missing (both can also live in ~/.local/bin).
for t in xcodegen gh; do
  command -v "$t" >/dev/null && continue
  command -v brew >/dev/null || { echo "$t is missing: install Homebrew from https://brew.sh (or put $t in ~/.local/bin), then run this again."; exit 1; }
  brew install "$t"
done
if ! command -v rustup >/dev/null && [ ! -x "$HOME/.cargo/bin/rustup" ]; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
rustup default stable >/dev/null
rustup target add aarch64-apple-ios
gh auth status >/dev/null 2>&1 || gh auth login --web --git-protocol https

say "Latest code"
git pull --ff-only || echo "(couldn't update: building what's here)"
if [ -d hz/.git ]; then
  git -C hz fetch -q origin horizon-src && git -C hz reset -q --hard FETCH_HEAD
else
  git clone -q --branch horizon-src --single-branch "https://github.com/$REPO" hz
fi
sh horizon/apply.sh hz

say "Horizon for iPhone (Rust; the first time takes a while)"
if ! (cd hz && IPHONEOS_DEPLOYMENT_TARGET=16.0 cargo rustc -p cryoxide-horizon --profile fast \
  --target aarch64-apple-ios -- --print native-static-libs > ../rust.log 2>&1); then
  grep -E "^error" -A12 rust.log | head -60
  echo "The Rust build failed: the whole log is rust.log"
  exit 1
fi
grep Finished rust.log || true

say "Java for iPhone and the preparer folder, from GitHub's newest successful build"
run=$(gh run list -R "$REPO" -w build-ipa.yml -s success -L 1 --json databaseId -q '.[0].databaseId')
rm -rf openjdk-out app/prepare-root
gh run download "$run" -R "$REPO" -n openjdk-ios -D openjdk-out
gh run download "$run" -R "$REPO" -n prepare-root -D app/prepare-root
# As on GitHub: blank each .class file's CAFEBABE (signing apps mistake it for a binary);
# Setup.swift puts it back when it copies the folder out of the app.
find app/prepare-root -name '*.class' | while read -r f; do
  printf '\0\0\0\0' | dd of="$f" bs=1 count=4 conv=notrunc 2>/dev/null
done

say "Link settings and licences"
rm -rf app/rust-out app/jdk app/lib
mkdir -p app/rust-out app/jdk
cp hz/target/aarch64-apple-ios/fast/libcryoxide_horizon.a app/rust-out/
cp -R openjdk-out/lib app/jdk/lib
cp -R openjdk-out/java-home app/lib
java=""
# libjvm as a normal archive; the JDK's native libraries are only found by name at run time
# (JIMAGE_Open, JNI_OnLoad_*), so force-load them (as build-ipa.yml does).
for a in app/jdk/lib/*.a; do
  n=$(basename "$a" .a)
  case "$n" in
    libjvm|libffi) java="$java -l${n#lib}" ;;
    *) java="$java -Wl,-force_load,\$(PROJECT_DIR)/jdk/lib/$n.a" ;;
  esac
done
libs=$(grep -o 'native-static-libs: .*' rust.log | tail -1 | sed 's/native-static-libs: //')
echo "OTHER_LDFLAGS = -ObjC -lcryoxide_horizon $libs $java -lc++ -lz -framework CoreFoundation -framework SystemConfiguration -framework Security" > app/Libs.xcconfig
[ -n "${TEAM:-}" ] && echo "DEVELOPMENT_TEAM = $TEAM" >> app/Libs.xcconfig
cp hz/LICENSE app/Resources/Licenses/Engine-LGPL-3.0.txt
cp hz/LICENSES/GPL-3.0.txt app/Resources/Licenses/Engine-GPL-3.0.txt
cp hz/LICENSES/MIT.txt app/Resources/Licenses/Engine-MIT.txt
cp hz/THIRD_PARTY_NOTICES.md app/Resources/Licenses/Engine-notices.txt
(cd hz && python3 ../scripts/licences.py) > app/Resources/Licenses/third-party.txt 2>/dev/null || true
cat openjdk-out/legal/LICENSE openjdk-out/legal/ASSEMBLY_EXCEPTION > app/Resources/Licenses/Java-OpenJDK.txt
for f in openjdk-out/legal/*/*.md; do [ -f "$f" ] && { echo "== ${f#openjdk-out/legal/}"; cat "$f"; echo; }; done > app/Resources/Licenses/Java-notices.txt

say "Xcode project"
(cd app && xcodegen generate -q)
open app/CryoxideMC.xcodeproj
cat <<'EOF'

Done. In Xcode:
  1. Click CryoxideMC (top of the left list), then the CryoxideMC target, then Signing & Capabilities.
     Under Team pick your Apple ID (Add an Account... the first time).
  2. At the top, choose your iPhone (plugged in, unlocked, Trust tapped).
  3. Press Run (the play button). Crashes and messages show in the panel at the bottom.
With a free Apple ID the app opens for 7 days; run it from Xcode again to renew.
EOF
