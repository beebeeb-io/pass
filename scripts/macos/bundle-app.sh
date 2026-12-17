#!/usr/bin/env bash
# Build "Beebeeb Pass.app" from the release binary and sign it.
#   scripts/macos/bundle-app.sh [out-dir]          out-dir defaults to target/macos
# Signing: APPLE_SIGNING_IDENTITY="Developer ID Application: ..." signs for distribution (hardened runtime);
# unset + profile embedded = the valid keychain identity whose cert is inside the profile (picked by SHA-1, never
# by name); unset + no profile = ad-hoc, for local checks only. MACOS_PASS_PROVISION_PROFILE=<file> embeds a profile and adds the
# Keychain group entitlements. SKIP_BUILD=1 reuses target/release. PASS_BINARY=<file> bundles that already built
# binary (e.g. a lipo universal one) instead of target/release/beebeeb-pass, and builds nothing; PASS_HOST_BINARY=<file>
# does the same for the native-messaging host beebeeb-pass-nm (default target/release/beebeeb-pass-nm). No notarize, no upload.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"
OUT="${1:-$ROOT/target/macos}"
APP="$OUT/Beebeeb Pass.app"
MAC="$ROOT/desktop/macos"
IDENTITY="${APPLE_SIGNING_IDENTITY:-}"
PROFILE="${MACOS_PASS_PROVISION_PROFILE:-}"
# scripts/macos/profile.sh writes the Development profile here; embed it automatically when present.
[[ -z "$PROFILE" && -f "$HOME/.beebeeb/pass-macos-dev.provisionprofile" ]] && PROFILE="$HOME/.beebeeb/pass-macos-dev.provisionprofile"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || { echo "cannot read workspace version" >&2; exit 1; }

if [[ -n "${PASS_BINARY:-}" ]]; then
  BIN="$PASS_BINARY"
  HOST="${PASS_HOST_BINARY:-}"
  [[ -n "$HOST" ]] || { echo "PASS_BINARY needs PASS_HOST_BINARY (the beebeeb-pass-nm host)" >&2; exit 1; }
else
  [[ "${SKIP_BUILD:-}" == 1 ]] || cargo build -p beebeeb-pass-desktop -p beebeeb-pass-nm --release --locked
  BIN="$ROOT/target/release/beebeeb-pass"
  HOST="${PASS_HOST_BINARY:-$ROOT/target/release/beebeeb-pass-nm}"
fi
[[ -f "$BIN" ]] || { echo "binary missing: $BIN" >&2; exit 1; }
[[ -f "$HOST" ]] || { echo "host binary missing: $HOST" >&2; exit 1; }

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/beebeeb-pass"
cp "$HOST" "$APP/Contents/MacOS/beebeeb-pass-nm"
cp "$MAC/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
sed "s/@VERSION@/$VERSION/g" "$MAC/Info.plist" > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null

ENT="$MAC/entitlements.plist"
if [[ -n "$PROFILE" ]]; then
  [[ -f "$PROFILE" ]] || { echo "provisioning profile not found: $PROFILE" >&2; exit 1; }
  cp "$PROFILE" "$APP/Contents/embedded.provisionprofile"
  ENT="$MAC/entitlements-keychain.plist"
fi

# Profile embedded and no override: sign with the valid identity whose cert the profile lists (SHA-1 match).
if [[ -z "$IDENTITY" && -n "$PROFILE" ]]; then
  valid="$(security find-identity -v -p codesigning | awk '/^ *[0-9]+\)/ {print toupper($2)}')"
  tmp="$(mktemp)"; trap 'rm -f "$tmp"' EXIT
  security cms -D -i "$PROFILE" > "$tmp" 2>/dev/null || { echo "cannot decode profile: $PROFILE" >&2; exit 1; }
  i=0
  while b64="$(plutil -extract "DeveloperCertificates.$i" raw -o - "$tmp" 2>/dev/null)"; do
    sha="$(printf '%s' "$b64" | base64 -d | openssl dgst -sha1 | awk '{print toupper($NF)}')"
    if grep -qx "$sha" <<<"$valid"; then IDENTITY="$sha"; break; fi
    i=$((i + 1))
  done
  [[ -n "$IDENTITY" ]] || { echo "no valid keychain identity matches a certificate in $PROFILE (expired or missing); set APPLE_SIGNING_IDENTITY to override" >&2; exit 1; }
fi
IDENTITY="${IDENTITY:--}"

opts=()
if [[ "$IDENTITY" == "-" ]]; then opts=(--timestamp=none)
elif [[ -n "$PROFILE" && "$IDENTITY" != Developer\ ID* ]]; then opts=(--options runtime --timestamp=none)  # Development cert: no timestamp service
else opts=(--options runtime --timestamp); fi
# Inside out: the host first (same identity and options, app group only, no sandbox), then the app.
codesign --force --sign "$IDENTITY" "${opts[@]}" --identifier io.beebeeb.pass.nm --entitlements "$MAC/entitlements-host.plist" "$APP/Contents/MacOS/beebeeb-pass-nm"
codesign --force --sign "$IDENTITY" "${opts[@]}" --entitlements "$ENT" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
echo "Built and signed ($([[ "$IDENTITY" == "-" ]] && echo ad-hoc || echo "$IDENTITY")): $APP"
