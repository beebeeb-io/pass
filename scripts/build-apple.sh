#!/usr/bin/env bash
# Builds the Beebeeb Pass UniFFI bindings for Apple platforms: an XCFramework (iOS device, iOS
# simulator, macOS) plus the generated Swift sources. Needs a Mac with Xcode; not run in CI or on Linux.
#
#   scripts/build-apple.sh [out-dir]      (default: target/apple)
#
# Output: <out>/BeebeebPassFFI.xcframework and <out>/swift/{beebeeb_pass_uniffi.swift,...}.
set -euo pipefail

[ "$(uname -s)" = "Darwin" ] || { echo "build-apple.sh needs macOS with Xcode" >&2; exit 1; }
command -v xcodebuild >/dev/null || { echo "xcodebuild not found (install Xcode)" >&2; exit 1; }

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/target/apple}"
CRATE=beebeeb-pass-uniffi
LIB=libbeebeeb_pass_uniffi.a
NAME=BeebeebPassFFI
TARGETS=(aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-apple-darwin x86_64-apple-darwin)

cd "$ROOT"
rustup target add "${TARGETS[@]}"

# .cargo/config.toml gives the 64-bit ARM builds the processor's own encryption; cargo skips it when RUSTFLAGS is set.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
export CARGO_PROFILE_RELEASE_OPT_LEVEL=3
# The C code in the crates is built for the oldest iOS the app runs on (ios/project.yml), not for the SDK's newest.
export IPHONEOS_DEPLOYMENT_TARGET=26.2

for t in "${TARGETS[@]}"; do
  cargo build --locked --release -p "$CRATE" --target "$t"
done

# Bindings come from the compiled library (library mode), so Swift matches the Rust exactly.
cargo build --locked --release -p "$CRATE" --features cli --bin uniffi-bindgen
HOST_LIB="$ROOT/target/aarch64-apple-darwin/release/$LIB"
rm -rf "$OUT"
mkdir -p "$OUT/swift" "$OUT/headers" "$OUT/lib"
"$ROOT/target/release/uniffi-bindgen" generate --library "$HOST_LIB" --language swift --out-dir "$OUT/swift"

# One module map + headers dir for every slice.
cp "$OUT"/swift/*.h "$OUT/headers/"
mv "$OUT"/swift/*.modulemap "$OUT/headers/module.modulemap"

# Fat libraries per platform (simulator and macOS combine two architectures).
t="target"
mkdir -p "$OUT/lib/ios" "$OUT/lib/ios-sim" "$OUT/lib/macos"
cp "$t/aarch64-apple-ios/release/$LIB" "$OUT/lib/ios/$LIB"
lipo -create "$t/aarch64-apple-ios-sim/release/$LIB" "$t/x86_64-apple-ios/release/$LIB" -output "$OUT/lib/ios-sim/$LIB"
lipo -create "$t/aarch64-apple-darwin/release/$LIB" "$t/x86_64-apple-darwin/release/$LIB" -output "$OUT/lib/macos/$LIB"

xcodebuild -create-xcframework \
  -library "$OUT/lib/ios/$LIB" -headers "$OUT/headers" \
  -library "$OUT/lib/ios-sim/$LIB" -headers "$OUT/headers" \
  -library "$OUT/lib/macos/$LIB" -headers "$OUT/headers" \
  -output "$OUT/$NAME.xcframework"

rm -rf "$OUT/lib" "$OUT/headers"
echo "done: $OUT/$NAME.xcframework and $OUT/swift/"
