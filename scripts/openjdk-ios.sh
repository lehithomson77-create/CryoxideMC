#!/bin/bash
# CryoxideMC: builds Java for iPhone with OpenJDK Mobile's Zero interpreter, which makes no
# machine code at run time, so it needs no JIT. The app uses it once, during first-launch setup,
# to run Horizon's exporters against the player's own Minecraft; the game itself has no Java.
#
#   scripts/openjdk-ios.sh OUT
#
# OUT/lib       static libraries the app links (libjvm, the class libraries' natives, libffi)
# OUT/include   jni.h and friends
# OUT/java-home the Java home the app ships as its "lib" folder (a jlink image: lib/modules,
#               conf/, ...), with only the modules Minecraft's code needs
#
# Runs on a macOS runner with Xcode, a boot JDK 26 on JAVA_HOME, autoconf and GNU make.
# Copyright (C) 2026 Frost Studios. GNU AGPL v3 or later. OpenJDK is GPLv2 with the Classpath
# Exception; ios-tools (symbol_keeper.cpp, the build recipe followed here) is AGPL v3.
set -euo pipefail

MOBILE_REPO=https://github.com/openjdk/mobile.git
MOBILE_SHA=c13417aa36f8f44755d0984b58aa735d0b41f233
TOOLS_SHA=2f0a489b48cdb13901185be051004f7a9c23bf14
LIBFFI_ZIP=https://github.com/openjdk-mobile/ios-tools/releases/download/libffi-build/libffi-ios.zip
# Minecraft's server code and the exporters: logging (log4j, java.logging), XML config, JMX,
# Unsafe (netty, fastutil), zip file systems, JFR's event classes, HTTP.
MODULES="java.base java.logging java.management java.naming java.net.http java.scripting \
java.security.sasl java.sql java.transaction.xa java.xml java.instrument java.prefs \
jdk.unsupported jdk.zipfs jdk.management jdk.jfr jdk.net jdk.crypto.ec jdk.charsets"

out=$(mkdir -p "$1" && cd "$1" && pwd)
work=${RUNNER_TEMP:-/tmp}/openjdk-ios
rm -rf "$work"
mkdir -p "$work"
cd "$work"

echo "::group::libffi for iOS"
curl -fsSL -o libffi-ios.zip "$LIBFFI_ZIP"
mkdir support
unzip -q libffi-ios.zip -d support
echo "::endgroup::"

echo "::group::OpenJDK Mobile sources ($MOBILE_SHA)"
git init -q mobile
git -C mobile fetch -q --depth 1 "$MOBILE_REPO" "$MOBILE_SHA"
git -C mobile checkout -q FETCH_HEAD
curl -fsSL -o mobile/src/hotspot/os/bsd/symbol_keeper.cpp \
  "https://raw.githubusercontent.com/openjdk-mobile/ios-tools/$TOOLS_SHA/openjdk-ext/src/hotspot/symbol_keeper.cpp"
# OpenJDK labels every Apple ARM64 target as MACOS_AARCH64, which incorrectly enables
# macOS W^X/JIT entry code on iOS Zero. Keep that code out of the iOS build.
python3 - <<'PY'
p="mobile/src/hotspot/share/utilities/macros.hpp"
s=open(p).read()
old="#define MACOS_AARCH64_ONLY(x) MACOS_ONLY(AARCH64_ONLY(x))\n#if defined(__APPLE__) && defined(AARCH64)\n#define MACOS_AARCH64 1\n#endif"
new="#if defined(__APPLE__) && defined(AARCH64) && !defined(__ENVIRONMENT_IPHONE_OS_VERSION_MIN_REQUIRED__)\n#define MACOS_AARCH64_ONLY(x) x\n#define MACOS_AARCH64 1\n#else\n#define MACOS_AARCH64_ONLY(x)\n#endif"
if old not in s: raise SystemExit("OpenJDK MACOS_AARCH64_ONLY definition not found")
open(p,"w").write(s.replace(old,new,1))
PY
# The target's platform headers still define MACOS_AARCH64 for iOS. Guard every
# W^X block explicitly: the declarations, inline definitions, and callers must agree.
python3 - <<'PY'
from pathlib import Path
root=Path("mobile/src/hotspot")
old="#ifdef MACOS_AARCH64"
new="#if defined(MACOS_AARCH64) && !defined(__ENVIRONMENT_IPHONE_OS_VERSION_MIN_REQUIRED__)"
changed=[]
for p in root.rglob("*"):
    if p.is_file() and p.suffix in (".hpp", ".cpp", ".inline.hpp"):
        s=p.read_text()
        if old in s:
            p.write_text(s.replace(old,new))
            changed.append(str(p))
# thread.inline.hpp uses an Apple/AArch64 guard rather than MACOS_AARCH64.
p=Path("mobile/src/hotspot/share/runtime/thread.inline.hpp")
s=p.read_text()
old_inline="#if defined(__APPLE__) && defined(AARCH64)"
new_inline="#if defined(__APPLE__) && defined(AARCH64) && !defined(__ENVIRONMENT_IPHONE_OS_VERSION_MIN_REQUIRED__)"
if old_inline not in s:
    raise SystemExit("OpenJDK thread.inline.hpp W^X guard not found")
p.write_text(s.replace(old_inline, new_inline, 1))
if not changed:
    raise SystemExit("No MACOS_AARCH64 guards found to patch")
print("iOS-excluded W^X guards in", len(changed), "HotSpot files")
PY
# This name is a Java capability accessor, not a native JNI entry point; retaining it
# as an extern in symbol_keeper creates an undefined reference in the iOS link.
sed -i '' '/Java_sun_nio_fs_UnixNativeDispatcher_fchmodatNoFollowSupported0/d' mobile/src/hotspot/os/bsd/symbol_keeper.cpp
echo "::endgroup::"

echo "::group::configure"
cd mobile
sdk=$(xcrun --sdk iphoneos --show-sdk-path)
bash configure \
  --with-conf-name=ios-aarch64-zero-release \
  --with-jvm-variants=zero \
  --disable-warnings-as-errors \
  --openjdk-target=aarch64-macos-ios \
  --with-sysroot="$sdk" \
  --with-libffi-include="$work/support/include/ffi" \
  --with-libffi-lib="$work/support" \
  --with-cups-include="$(xcrun --sdk macosx --show-sdk-path)/usr/include" \
  --with-native-debug-symbols=none
echo "::endgroup::"

echo "::group::make static-libs-image"
make LOG=warn CONF=ios-aarch64-zero-release static-libs-image
echo "::endgroup::"

build=$work/mobile/build/ios-aarch64-zero-release
jdk=$build/jdk

echo "::group::static libraries"
mkdir -p "$out/lib" "$out/include"
# Only the natives of the modules shipped. Not libjsig (it replaces signal handling), libjli
# (the java launcher), or the debugger, attach and smart-card ones.
for lib in java jimage net nio zip verify management management_ext prefs extnet syslookup fallbackLinker; do
  [ -f "$build/images/static-libs/lib/lib$lib.a" ] && cp "$build/images/static-libs/lib/lib$lib.a" "$out/lib/"
done
cp "$build"/images/static-libs/lib/zero/libjvm.a "$out/lib/"
cp "$work"/support/libffi.a "$out/lib/"
cp -R "$jdk"/include/. "$out/include/"
[ -d "$out/include/ios" ] && cp "$out"/include/ios/* "$out/include/"
ls -la "$out/lib"
echo "::endgroup::"

echo "::group::licences"
mkdir -p "$out/legal"
cp "$work"/mobile/LICENSE "$work"/mobile/ASSEMBLY_EXCEPTION "$out/legal/"
cp "$work"/mobile/ADDITIONAL_LICENSE_INFO "$out/legal/" 2>/dev/null || true
for module in $MODULES; do
  [ -d "$jdk/legal/$module" ] && cp -RL "$jdk/legal/$module" "$out/legal/" || true
done
echo "::endgroup::"

echo "::group::Java home (jlink)"
# jlink and jmod of the same version, for macOS (the build machine): a cross build that only
# makes static libraries makes no build JDK, so build one from the same sources.
echo "::endgroup::"
echo "::group::macOS JDK of the same version (for jlink)"
# Without symbol_keeper.cpp: it names the class-library natives a static iPhone libjvm needs,
# which a normal macOS libjvm.dylib doesn't link with.
rm -f "$work/mobile/src/hotspot/os/bsd/symbol_keeper.cpp"
(cd "$work/mobile" && bash configure --with-conf-name=macos-aarch64 --disable-warnings-as-errors \
  --with-native-debug-symbols=none >/dev/null && make LOG=warn CONF=macos-aarch64 jdk-image)
host_jdk=$work/mobile/build/macos-aarch64/images/jdk
jlink=$host_jdk/bin/jlink
jmod=$host_jdk/bin/jmod
[ -x "$jlink" ] || { echo "no jlink in $host_jdk" >&2; exit 1; }
"$jlink" --version
echo "::endgroup::"
echo "::group::Java home (jlink)"
# java.base carries the files Java reads from its home: time zones, security, configuration.
libs=$work/base-libs
mkdir -p "$libs"
# -L: the exploded image's files are symlinks into the build tree; copy what they point to.
rsync -aL --exclude '*.a' --exclude '*.dylib' --exclude '*.dSYM' --exclude 'server/' \
  --exclude 'zero/' --exclude 'client/' --exclude 'src.zip' --exclude 'ct.sym' \
  --exclude 'modules' "$jdk/lib/" "$libs/" || [ $? = 23 ]
conf=$work/base-conf
rsync -aL "$jdk/conf/" "$conf/" || [ $? = 23 ]
find "$libs" "$conf" -type l -delete
ls -la "$libs" "$conf"
mkdir -p "$work/jmods"
picked=()
for module in $MODULES; do
  [ -d "$jdk/modules/$module" ] || { echo "skipping $module (not built)"; continue; }
  extra=()
  if [ "$module" = java.base ]; then
    extra=(--libs "$libs" --config "$conf")
  fi
  "$jmod" create --class-path "$jdk/modules/$module" --target-platform ios-aarch64 \
    ${extra[@]+"${extra[@]}"} "$work/jmods/$module.jmod"
  picked+=("$module")
done
list=$(IFS=,; echo "${picked[*]}")
"$jlink" --module-path "$work/jmods" --add-modules "$list" --output "$out/java-home" \
  --no-header-files --no-man-pages --strip-debug
du -sh "$out/java-home"
find "$out/java-home" -maxdepth 2
echo "::endgroup::"
