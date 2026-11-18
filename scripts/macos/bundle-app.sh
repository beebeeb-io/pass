#!/usr/bin/env bash
# Build "Beebeeb Pass.app" from the release binary and sign it.
#   scripts/macos/bundle-app.sh [out-dir]          out-dir defaults to target/macos
# Signing: APPLE_SIGNING_IDENTITY="Developer ID Application: ..." signs for distribution (hardened runtime);
# unset means ad-hoc, for local checks only. MACOS_PASS_PROVISION_PROFILE=<file> embeds a profile and adds the
# Keychain group entitlements. SKIP_BUILD=1 reuses target/release. No notarize, no upload.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"
OUT="${1:-$ROOT/target/macos}"
APP="$OUT/Beebeeb Pass.app"
MAC="$ROOT/desktop/macos"
IDENTITY="${APPLE_SIGNING_IDENTITY:--}"
PROFILE="${MACOS_PASS_PROVISION_PROFILE:-}"
# scripts/macos/profile.sh writes the Development profile here; embed it automatically when present.
[[ -z "$PROFILE" && -f "$HOME/.beebeeb/pass-macos-dev.provisionprofile" ]] && PROFILE="$HOME/.beebeeb/pass-macos-dev.provisionprofile"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || { echo "cannot read workspace version" >&2; exit 1; }

[[ "${SKIP_BUILD:-}" == 1 ]] || cargo build -p beebeeb-pass-desktop --release --locked
BIN="$ROOT/target/release/beebeeb-pass"
[[ -f "$BIN" ]] || { echo "binary missing: $BIN" >&2; exit 1; }

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/beebeeb-pass"
cp "$MAC/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
sed "s/@VERSION@/$VERSION/g" "$MAC/Info.plist" > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null

ENT="$MAC/entitlements.plist"
if [[ -n "$PROFILE" ]]; then
  [[ -f "$PROFILE" ]] || { echo "provisioning profile not found: $PROFILE" >&2; exit 1; }
  cp "$PROFILE" "$APP/Contents/embedded.provisionprofile"
  ENT="$MAC/entitlements-keychain.plist"
fi

opts=()
[[ "$IDENTITY" != "-" ]] && opts=(--options runtime --timestamp)
[[ "$IDENTITY" == "-" ]] && opts=(--timestamp=none)
codesign --force --sign "$IDENTITY" "${opts[@]}" --entitlements "$ENT" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
echo "Built and signed ($([[ "$IDENTITY" == "-" ]] && echo ad-hoc || echo "$IDENTITY")): $APP"
