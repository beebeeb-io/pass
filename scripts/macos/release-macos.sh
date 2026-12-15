#!/usr/bin/env bash
# release-macos.sh: clean checkout -> notarized, stapled UNIVERSAL (arm64 + x86_64) "Beebeeb Pass.app" zip.
# Local only, on the Mac that holds the Developer ID key. Fail-closed, in order:
#   1 clean tree + version   2 both rustup targets   3 release build per target (deployment target = Info.plist)
#   4 lipo universal, both archs checked   5 bundle + sign (bundle-app.sh)   6 notarize (must be Accepted)
#   7 staple + validate + spctl   8 ditto zip + sha256 file.
# The host beebeeb-pass-nm is built, lipo'd, signed inside the app and covered by the one notarisation zip.
# Prints the zip path and sha256. Uploads nothing.
#   scripts/macos/release-macos.sh [--dry-run]     --dry-run: run the read-only gates, print every other command, run none
# Env (no secret stored here):
#   APPLE_SIGNING_IDENTITY       [Developer ID Application: Devidee B.V. (R8352WDJJR)]
#   MACOS_PASS_PROVISION_PROFILE [~/.private_keys/macos-developer-id-profiles/BeebeebPass.provisionprofile]
#   BB_NOTARY_KEY_ID [ASC_KEY_ID]  BB_NOTARY_ISSUER [issuer id]  BB_NOTARY_KEY_PATH [~/.private_keys/AuthKey_<key id>.p8]
#   BB_NOTARY_TIMEOUT [45m]        PASS_RELEASE_OUT [target/macos-release]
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

IDENTITY="${APPLE_SIGNING_IDENTITY:-Developer ID Application: Devidee B.V. (R8352WDJJR)}"
PROFILE="${MACOS_PASS_PROVISION_PROFILE:-$HOME/.private_keys/macos-developer-id-profiles/BeebeebPass.provisionprofile}"
KEY_ID="${BB_NOTARY_KEY_ID:-ASC_KEY_ID}"
ISSUER="${BB_NOTARY_ISSUER:-00000000-0000-0000-0000-000000000000}"
KEY_PATH="${BB_NOTARY_KEY_PATH:-$HOME/.private_keys/AuthKey_${KEY_ID}.p8}"
TIMEOUT="${BB_NOTARY_TIMEOUT:-45m}"
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
PLIST="$ROOT/desktop/macos/Info.plist"

step=0
banner() { step=$((step + 1)); printf '\n==> [%s/8] %s\n' "$step" "$1"; }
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
ZIP="$OUT/beebeeb-pass-macos-universal-$VERSION.zip"
NOTARY_ZIP="$OUT/notarize-$VERSION.zip"

banner "release build per target"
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

banner "notarize"
run rm -f "$NOTARY_ZIP"
run ditto -c -k --keepParent "$APP" "$NOTARY_ZIP"
notary_args=(--key "$KEY_PATH" --key-id "$KEY_ID" --issuer "$ISSUER")
printf '    + xcrun notarytool submit %q --wait --timeout %s --output-format json (key args omitted)\n' "$NOTARY_ZIP" "$TIMEOUT"
if ((! DRY)); then
  res="$(xcrun notarytool submit "$NOTARY_ZIP" "${notary_args[@]}" --wait --timeout "$TIMEOUT" --output-format json)" ||
    die "notarytool submit failed"
  sub_id="$(plutil -extract id raw -o - - <<<"$res" 2>/dev/null || true)"
  status="$(plutil -extract status raw -o - - <<<"$res" 2>/dev/null || true)"
  if [[ "$status" != Accepted ]]; then
    echo "    notarization status: '${status:-unknown}'; notary log:" >&2
    [[ -z "$sub_id" ]] || xcrun notarytool log "$sub_id" "${notary_args[@]}" >&2 || true
    die "notarization was not Accepted"
  fi
  echo "    Accepted (submission $sub_id)"
  rm -f "$NOTARY_ZIP"
fi

banner "staple and verify"
run xcrun stapler staple "$APP"
run xcrun stapler validate "$APP"
run spctl -a -vvv -t exec "$APP"
if ((! DRY)); then
  spctl -a -vvv -t exec "$APP" 2>&1 | grep -q "Notarized Developer ID" || die "spctl does not report Notarized Developer ID"
fi

banner "zip and sha256"
run rm -f "$ZIP" "$ZIP.sha256"
run ditto -c -k --keepParent "$APP" "$ZIP"
if ((DRY)); then
  echo "    (dry-run) would write $ZIP and $ZIP.sha256"
  echo "DRY RUN complete: no build, signature or upload was made."
else
  sha="$(shasum -a 256 "$ZIP" | awk '{print $1}')"
  printf '%s  %s\n' "$sha" "$(basename "$ZIP")" >"$ZIP.sha256"
  echo "DONE"
  echo "zip     $ZIP"
  echo "sha256  $sha"
fi
