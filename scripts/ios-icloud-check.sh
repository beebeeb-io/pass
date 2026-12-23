#!/bin/bash
# Which iCloud containers does a signed build of Pass claim? Prints them for the app and the AutoFill extension, from
# the code signature and from the embedded provisioning profile. Exit 1 unless the app has exactly the container of its
# variant (BB_ICLOUD_ID_* in ios/project.yml) in both, and the extension has none. macOS only; changes nothing.
# Usage: scripts/ios-icloud-check.sh <path to .ipa or .app>
set -euo pipefail

PB="${PLISTBUDDY:-/usr/libexec/PlistBuddy}"
YML="$(cd "$(dirname "$0")/.." && pwd)/ios/project.yml"

die() { echo "ios-icloud-check: $*" >&2; exit 1; }

[ $# -eq 1 ] || die "usage: ios-icloud-check.sh <.ipa|.app>"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

case "$1" in
  *.ipa)
    [ -f "$1" ] || die "no such file: $1"
    unzip -q "$1" -d "$TMP/ipa" || die "cannot unzip $1"
    set -- "$TMP"/ipa/Payload/*.app
    [ $# -eq 1 ] || die "expected one .app in the .ipa"
    ;;
esac
APP="${1%/}"
[ -d "$APP" ] || die "no .app at $APP"

BUNDLE_ID="$("$PB" -c 'Print :CFBundleIdentifier' "$APP/Info.plist")" || die "no bundle id in $APP/Info.plist"
VARIANT=""
for v in prod test; do
  [ "$BUNDLE_ID" = "$(sed -n "s/^ *BB_APP_ID_$v: *//p" "$YML")" ] && VARIANT=$v
done
[ -n "$VARIANT" ] || die "$BUNDLE_ID is not a Pass app id in ios/project.yml"
WANT="$(sed -n "s/^ *BB_ICLOUD_ID_$VARIANT: *//p" "$YML")"
[ -n "$WANT" ] || die "no BB_ICLOUD_ID_$VARIANT in ios/project.yml"

# The values of one entitlement on one line, space separated; nothing when the key is absent.
ids() { # <plist> <key path>
  local out
  out="$("$PB" -c "Print $2" "$1" 2>/dev/null)" || return 0
  printf '%s\n' "$out" | sed -e '/^Array {$/d' -e '/^}$/d' -e 's/^ *//' | tr '\n' ' ' | sed 's/ *$//'
}

FAIL=0
# <label> <bundle> <wanted id, empty for none>
check() {
  local label="$1" bundle="$2" want="$3" src file prefix key got
  codesign -d --entitlements - --xml "$bundle" >"$TMP/signature.plist" 2>"$TMP/codesign.log" \
    || die "$label: not signed, or the signature cannot be read: $(cat "$TMP/codesign.log")"
  [ -f "$bundle/embedded.mobileprovision" ] || die "$label: no embedded.mobileprovision (not a signed device build)"
  security cms -D -i "$bundle/embedded.mobileprovision" >"$TMP/profile.plist" 2>"$TMP/cms.log" \
    || die "$label: cannot decode the profile: $(cat "$TMP/cms.log")"
  for src in signature profile; do
    file="$TMP/$src.plist"
    prefix=""
    [ $src = profile ] && prefix=":Entitlements"
    # An unreadable plist must not count as "no containers".
    "$PB" -c "Print ${prefix:-:}" "$file" >/dev/null 2>&1 || die "$label: no entitlements in the $src"
    for key in icloud-container-identifiers ubiquity-container-identifiers icloud-container-development-container-identifiers; do
      got="$(ids "$file" "$prefix:com.apple.developer.$key")"
      echo "$label $src $key: ${got:-(none)}"
      # The development list is only in development profiles: it may be absent, but never name another container.
      if [ $key = icloud-container-development-container-identifiers ] && [ -z "$got" ]; then continue; fi
      if [ "$got" != "$want" ]; then
        echo "  FAIL: expected ${want:-(none)}"
        FAIL=1
      fi
    done
  done
}

echo "$BUNDLE_ID ($VARIANT), expected container: $WANT"
check app "$APP" "$WANT"
EXTENSIONS=0
for appex in "$APP"/PlugIns/*.appex; do
  [ -d "$appex" ] || continue
  EXTENSIONS=$((EXTENSIONS + 1))
  check "$(basename "$appex")" "$appex" ""
done
[ -d "$APP/PlugIns/AutoFill.appex" ] || { echo "  FAIL: no PlugIns/AutoFill.appex in the app"; FAIL=1; }

[ $FAIL -eq 0 ] || die "FAILED"
echo "ios-icloud-check: OK ($VARIANT, $EXTENSIONS extension(s) without a container)"
