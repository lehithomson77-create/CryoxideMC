#!/usr/bin/env bash
# Xcode runs this before compiling: it builds the Rust engine as a static
# library for the device (or simulator) and puts it where the linker looks.
set -euo pipefail

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

case "${PLATFORM_NAME:-iphoneos}" in
    iphonesimulator) target=aarch64-apple-ios-sim ;;
    *) target=aarch64-apple-ios ;;
esac

# Xcode points SDKROOT at the iOS SDK, which breaks build scripts compiled
# for the Mac itself; the cc crate finds the right SDK for each target.
unset SDKROOT LIBRARY_PATH

root="${PROJECT_DIR:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$root"
cargo build -p oxide-core --release --target "$target"
mkdir -p rust-out
cp "target/$target/release/liboxide_core.a" rust-out/liboxide_core.a
