#!/usr/bin/env bash
# release-macos.sh: clean checkout -> notarized, stapled UNIVERSAL (arm64 + x86_64) dmg holding "Beebeeb Pass.app".
# Local only, on the Mac that holds the Developer ID key. Fail-closed, in order:
#   1 clean tree + version   2 both rustup targets   3 release build per target (deployment target = Info.plist)
#   4 lipo universal, both archs checked   5 bundle + sign (bundle-app.sh)   6 notarize the app (must be Accepted)
#   7 staple + validate + spctl the app   8 make-dmg.sh (UDZO, Applications symlink)   9 codesign the dmg (timestamp)
#   10 notarize the dmg (must be Accepted)   11 staple + validate + spctl -t open (Notarized Developer ID) the dmg.
# The host beebeeb-pass-nm is built, lipo'd, signed inside the app and covered by the app notarisation.
# Writes beebeeb-pass-macos-universal-<version>.dmg and .dmg.sha256 (no zip). Last two lines: "dmg <path>", "sha256 <hex>".
# Uploads nothing.
#   scripts/macos/release-macos.sh [--dry-run]     --dry-run: run the read-only gates, print every other command, run none
# Env (no secret stored here):
# Env, all required, no defaults (the maintainers keep their values in a private env file; source it first):
#   APPLE_SIGNING_IDENTITY       the "Developer ID Application: ..." identity
#   MACOS_PASS_PROVISION_PROFILE path of the Developer ID provisioning profile
#   BB_NOTARY_KEY_ID  BB_NOTARY_ISSUER  BB_NOTARY_KEY_PATH   App Store Connect API key id, issuer id, .p8 path
# Optional: BB_NOTARY_TIMEOUT [45m]  PASS_RELEASE_OUT [target/macos-release]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

DRY=0
case "${1:-}" in
  "") ;;
  --dry-run) DRY=1 ;;
  *) echo "usage: scripts/macos/release-macos.sh [--dry-run]" >&2; exit 2 ;;
esac
[[ $# -le 1 ]] || { echo "usage: scripts/macos/release-macos.sh [--dry-run]" >&2; exit 2; }

for v in APPLE_SIGNING_IDENTITY MACOS_PASS_PROVISION_PROFILE BB_NOTARY_KEY_ID BB_NOTARY_ISSUER BB_NOTARY_KEY_PATH; do
  [[ -n "${!v:-}" ]] || { echo "missing environment variable $v (see the header of this script)" >&2; exit 2; }
done
IDENTITY="$APPLE_SIGNING_IDENTITY"
PROFILE="$MACOS_PASS_PROVISION_PROFILE"
KEY_ID="$BB_NOTARY_KEY_ID"
ISSUER="$BB_NOTARY_ISSUER"
KEY_PATH="$BB_NOTARY_KEY_PATH"
TIMEOUT="${BB_NOTARY_TIMEOUT:-45m}"
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
PLIST="$ROOT/desktop/macos/Info.plist"

step=0
banner() { step=$((step + 1)); printf '\n==> [%s/11] %s\n' "$step" "$1"; }
die() { printf 'FAILED at step %s: %s\n' "$step" "$1" >&2; exit 1; }
# run <cmd...>: print, run unless --dry-run, stop on failure
run() {
  printf '    +'; printf ' %q' "$@"; printf '\n'
  ((DRY)) && return 0
  "$@" || die "command failed: $1"
}

banner "clean tree and version"
[[ -z "$(git status --porcelain)" ]] || die "working tree is not clean; commit or stash first"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "workspace version '$VERSION' is not plain semver"
DEPLOY="$(sed -n 's|.*<key>LSMinimumSystemVersion</key><string>\(.*\)</string>.*|\1|p' "$PLIST" | head -1)"
[[ -n "$DEPLOY" ]] || die "LSMinimumSystemVersion not found in $PLIST"
echo "    version $VERSION, commit $(git rev-parse --short HEAD), deployment target $DEPLOY"
if ((! DRY)); then
  [[ "$(uname -s)" == Darwin ]] || die "run this on a Mac"
  [[ -f "$PROFILE" ]] || die "Developer ID profile not found: $PROFILE (set MACOS_PASS_PROVISION_PROFILE)"
  [[ -f "$KEY_PATH" ]] || die "App Store Connect key not found: $KEY_PATH (set BB_NOTARY_KEY_PATH)"
fi

banner "rustup targets"
installed="$(rustup target list --installed 2>/dev/null || true)"
for t in "${TARGETS[@]}"; do
  grep -qx "$t" <<<"$installed" || die "rust target $t missing; add it: rustup target add $t"
done
echo "    both targets present"

TD="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="${PASS_RELEASE_OUT:-$ROOT/target/macos-release}"
UNI="$OUT/beebeeb-pass-universal"
UNI_HOST="$OUT/beebeeb-pass-nm-universal"
APP="$OUT/Beebeeb Pass.app"
DMG="$OUT/beebeeb-pass-macos-universal-$VERSION.dmg"
VOLNAME="Beebeeb Pass $VERSION"
NOTARY_ZIP="$OUT/notarize-$VERSION.zip"

banner "release build per target"
# .cargo/config.toml gives the 64-bit ARM builds the processor's own encryption; cargo skips it when RUSTFLAGS is set.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
export CARGO_PROFILE_RELEASE_OPT_LEVEL=3
for t in "${TARGETS[@]}"; do
  run env MACOSX_DEPLOYMENT_TARGET="$DEPLOY" cargo build -p beebeeb-pass-desktop -p beebeeb-pass-nm --release --locked --target "$t" --features beebeeb-pass-desktop/unix-link,beebeeb-pass-nm/unix-link
done

banner "universal binary"
run mkdir -p "$OUT"
run lipo -create -output "$UNI" "$TD/aarch64-apple-darwin/release/beebeeb-pass" "$TD/x86_64-apple-darwin/release/beebeeb-pass"
run lipo -create -output "$UNI_HOST" "$TD/aarch64-apple-darwin/release/beebeeb-pass-nm" "$TD/x86_64-apple-darwin/release/beebeeb-pass-nm"
if ((! DRY)); then
  for f in "$UNI" "$UNI_HOST"; do
    archs="$(lipo -archs "$f")"
    for a in arm64 x86_64; do
      grep -qw "$a" <<<"$archs" || die "universal binary $(basename "$f") lacks $a (has: $archs)"
    done
    echo "    $(basename "$f") archs: $archs"
  done
fi

banner "bundle and sign (app and beebeeb-pass-nm host: Developer ID, hardened runtime, timestamp, profile embedded)"
run env PASS_BINARY="$UNI" PASS_HOST_BINARY="$UNI_HOST" APPLE_SIGNING_IDENTITY="$IDENTITY" MACOS_PASS_PROVISION_PROFILE="$PROFILE" \
  scripts/macos/bundle-app.sh "$OUT"

notarize() {  # notarize <file>: submit, wait, require Accepted (else print the notary log)
  local f="$1" res sub_id status
  printf '    + xcrun notarytool submit %q --wait --timeout %s --output-format json (key args omitted)\n' "$f" "$TIMEOUT"
  ((DRY)) && return 0
  res="$(xcrun notarytool submit "$f" "${notary_args[@]}" --wait --timeout "$TIMEOUT" --output-format json)" ||
    die "notarytool submit failed"
  sub_id="$(plutil -extract id raw -o - - <<<"$res" 2>/dev/null || true)"
  status="$(plutil -extract status raw -o - - <<<"$res" 2>/dev/null || true)"
  if [[ "$status" != Accepted ]]; then
    echo "    notarization status: '${status:-unknown}'; notary log:" >&2
    [[ -z "$sub_id" ]] || xcrun notarytool log "$sub_id" "${notary_args[@]}" >&2 || true
    die "notarization was not Accepted"
  fi
  echo "    Accepted (submission $sub_id)"
}
notary_args=(--key "$KEY_PATH" --key-id "$KEY_ID" --issuer "$ISSUER")

banner "notarize the app"
run rm -f "$NOTARY_ZIP"
run ditto -c -k --keepParent "$APP" "$NOTARY_ZIP"
notarize "$NOTARY_ZIP"
((DRY)) || rm -f "$NOTARY_ZIP"

banner "staple and verify the app"
run xcrun stapler staple "$APP"
run xcrun stapler validate "$APP"
run spctl -a -vvv -t exec "$APP"
if ((! DRY)); then
  spctl -a -vvv -t exec "$APP" 2>&1 | grep -q "Notarized Developer ID" || die "spctl does not report Notarized Developer ID (app)"
fi

banner "build the dmg"
run rm -f "$DMG" "$DMG.sha256"
run scripts/macos/make-dmg.sh "$APP" "$DMG" "$VOLNAME"

banner "sign the dmg (Developer ID, timestamp)"
run codesign --force --sign "$IDENTITY" --timestamp "$DMG"
run codesign --verify --verbose=2 "$DMG"

banner "notarize the dmg"
notarize "$DMG"

banner "staple and verify the dmg"
run xcrun stapler staple "$DMG"
run xcrun stapler validate "$DMG"
run spctl -a -t open --context context:primary-signature -vv "$DMG"
if ((! DRY)); then
  spctl -a -t open --context context:primary-signature -vv "$DMG" 2>&1 | grep -q "Notarized Developer ID" || die "spctl does not report Notarized Developer ID (dmg)"
fi

echo "    sha256 file"
if ((DRY)); then
  echo "    (dry-run) would write $DMG and $DMG.sha256"
  echo "DRY RUN complete: no build, signature or upload was made."
else
  sha="$(shasum -a 256 "$DMG" | awk '{print $1}')"
  printf '%s  %s\n' "$sha" "$(basename "$DMG")" >"$DMG.sha256"
  echo "dmg     $DMG"
  echo "sha256  $sha"
fi
