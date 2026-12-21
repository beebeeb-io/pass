#!/usr/bin/env bash
# make-dmg.sh <app> <out.dmg> <volume name>: UDZO dmg holding the app and an Applications symlink.
# Builds only; signing and notarization stay in release-macos.sh.
set -euo pipefail
[[ $# -eq 3 ]] || { echo "usage: scripts/macos/make-dmg.sh <app> <out.dmg> <volume name>" >&2; exit 2; }
APP="$1"; OUT="$2"; VOL="$3"
[[ -d "$APP" ]] || { echo "make-dmg: app not found: $APP" >&2; exit 1; }
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/make-dmg.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
# ditto keeps the stapled ticket, signatures, xattrs and symlinks intact
ditto "$APP" "$STAGE/$(basename "$APP")"
ln -s /Applications "$STAGE/Applications"
rm -f "$OUT"
hdiutil create -quiet -volname "$VOL" -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$OUT"
echo "make-dmg: $OUT"
