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
# OpenJDK labels every Apple ARM64 target as MACOS_AARCH64, which enables macOS W^X/JIT code
# (WXMode, Thread::init_wx, os::current_thread_enable_wx, ThreadWXEnable, ...) on iOS Zero.
# Zero makes no machine code, and its os_cpu layer lacks DefaultWXWriteMode and
# os::thread_wx_enable_write_impl, so keep the whole W^X feature out of the iOS build.
#
# iOS is detected by either __IOS__ (passed by OpenJDK's configure for the iOS target,
# CFLAGS_OS_DEF_JVM in flags-cflags.m4) or clang's __ENVIRONMENT_IPHONE_OS_VERSION_MIN_REQUIRED__
# (clang infers the iOS platform from -isysroot <iPhoneOS.sdk>). Either one excludes W^X;
# macOS builds define neither and keep W^X unchanged.
#
# Fix it at the source of truth: MACOS_AARCH64 / MACOS_AARCH64_ONLY (macros.hpp), plus the
# three places that use a raw __APPLE__ && AARCH64 test instead of MACOS_AARCH64, so the
# declarations (thread.hpp, os.hpp), inline definitions (thread.inline.hpp), the zero os_cpu
# definition (os_bsd_zero.cpp) and every MACOS_AARCH64_ONLY caller always agree.
python3 - <<'PY'
from pathlib import Path
root=Path("mobile/src/hotspot")
def patch(rel, old, new, count=1):
    p=root/rel
    s=p.read_text()
    if s.count(old)!=count:
        raise SystemExit(f"{rel}: expected {count} occurrence(s) of {old!r}, found {s.count(old)}")
    p.write_text(s.replace(old,new))
patch("share/utilities/macros.hpp",
  "#define MACOS_AARCH64_ONLY(x) MACOS_ONLY(AARCH64_ONLY(x))\n#if defined(__APPLE__) && defined(AARCH64)\n#define MACOS_AARCH64 1\n#endif",
  "#if defined(__IOS__) || defined(__ENVIRONMENT_IPHONE_OS_VERSION_MIN_REQUIRED__)\n#define OXIDE_IOS_TARGET 1\n#endif\n#if defined(__APPLE__) && defined(AARCH64) && !defined(OXIDE_IOS_TARGET)\n#define MACOS_AARCH64_ONLY(x) x\n#define MACOS_AARCH64 1\n#else\n#define MACOS_AARCH64_ONLY(x)\n#endif")
patch("share/runtime/thread.inline.hpp",
  "#if defined(__APPLE__) && defined(AARCH64)\n", "#ifdef MACOS_AARCH64\n")
patch("share/runtime/thread.inline.hpp",
  "#endif // __APPLE__ && AARCH64", "#endif // MACOS_AARCH64")
patch("os_cpu/bsd_zero/os_bsd_zero.cpp",
  "#if defined(AARCH64) && defined(__APPLE__)\n", "#ifdef MACOS_AARCH64\n")
print("W^X excluded from iOS HotSpot via MACOS_AARCH64")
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

echo "::group::make <module>-java (the classes of every module shipped)"
# static-libs-image only compiles the Java of modules that have native code (Main.gmk:
# "$m-static-libs: $m-java" for STATIC_LIBS_MODULES), so pure-Java modules such as jdk.zipfs,
# java.sql or jdk.unsupported never reach jdk/modules/. Ask for each module's classes by name.
# Not "java" or "exploded-image": those build every module (java.desktop and the rest) and their
# native libraries too, which we don't ship and which aren't meant to build for iOS.
# <module>-java pulls in the module's gensrc and the -java of every module it requires.
make LOG=warn CONF=ios-aarch64-zero-release $(for m in $MODULES; do printf '%s-java ' "$m"; done)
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
# The iPhone build (static-libs-image) never makes them (java.security, cacerts, tzdb.dat and
# the policy files come from the gendata step), so take them from the macOS JDK just built from
# the same sources: they're the same on every Unix. Only jvm.cfg is the iPhone build's (zero).
libs=$work/base-libs
mkdir -p "$libs"
rsync -aL --exclude '*.a' --exclude '*.dylib' --exclude '*.dSYM' --exclude 'server/' \
  --exclude 'zero/' --exclude 'client/' --exclude 'src.zip' --exclude 'ct.sym' \
  --exclude 'modules' --exclude 'jvm.cfg' --exclude 'classlist' --exclude '*.jsa' \
  --exclude 'jspawnhelper' --exclude 'jexec' "$host_jdk/lib/" "$libs/" || [ $? = 23 ]
cp -L "$jdk/lib/jvm.cfg" "$libs/jvm.cfg"
conf=$work/base-conf
rsync -aL "$host_jdk/conf/" "$conf/" || [ $? = 23 ]
for f in "$conf/security/java.security" "$libs/security/cacerts" "$libs/tzdb.dat"; do
  [ -f "$f" ] || { echo "Java home would lack ${f#$work/}" >&2; exit 1; }
done
find "$libs" "$conf" -type l -delete
ls -la "$libs" "$conf"
mkdir -p "$work/jmods"
for module in $MODULES; do
  # Fail rather than leave a module out: a missing one only shows up on the phone, as an error
  # deep in Minecraft's code (no jdk.zipfs: "No jar file system provider found").
  [ -f "$jdk/modules/$module/module-info.class" ] || {
    echo "the iPhone build made no classes for $module ($jdk/modules/$module)" >&2; exit 1; }
  extra=()
  if [ "$module" = java.base ]; then
    extra=(--libs "$libs" --config "$conf")
  fi
  "$jmod" create --class-path "$jdk/modules/$module" --target-platform ios-aarch64 \
    ${extra[@]+"${extra[@]}"} "$work/jmods/$module.jmod"
done
list=$(echo $MODULES | tr ' ' ',')
"$jlink" --module-path "$work/jmods" --add-modules "$list" --output "$out/java-home" \
  --no-header-files --no-man-pages --strip-debug
# The release file's MODULES line is what jlink actually linked; check every module made it.
shipped=" $(sed -n 's/^MODULES="\(.*\)"$/\1/p' "$out/java-home/release") "
for module in $MODULES; do
  case "$shipped" in *" $module "*) ;; *)
    echo "the Java home lacks $module (release lists:$shipped)" >&2; exit 1 ;; esac
done
du -sh "$out/java-home"
find "$out/java-home" -maxdepth 2
echo "::endgroup::"
