#!/usr/bin/env bash
# Proof run on the simulator against the localhost dev API: sign in, unlock with the recovery phrase, lock,
# unlock with the password, open a login, reveal, sign out. A simctl screenshot per screen goes to
# $EVIDENCE next to its Pass design frame name. Ends signed out (in-app Sign out) and wipes the app container.
#   BB_API_LOG=… BB_API_BASE=http://localhost:3011 IOS_SIM_UDID=… scripts/ios-prove.sh <email> <password> "<12 words>"
set -euo pipefail
. "$(dirname "$0")/ios-lib.sh"
EMAIL="$1" PASSWORD="$2" PHRASE="$3"
EVIDENCE="${EVIDENCE:-$HOME/Development/Beebeeb/beebeeb.io/board/evidence/pass-apple/14}"
mkdir -p "$EVIDENCE"
ios_require_localhost
ios_build
state=$(ios_boot)
xcrun simctl uninstall "$IOS_SIM_UDID" $IOS_BUNDLE_ID 2>/dev/null || true
xcrun simctl install "$IOS_SIM_UDID" "$IOS_APP"
m() { maestro --udid "$IOS_SIM_UDID" test -e EMAIL="$EMAIL" -e PASSWORD="$PASSWORD" -e PHRASE="$PHRASE" "$ROOT/ios/maestro/$1.yaml" >/dev/null; }
shot() { sleep 1; xcrun simctl io "$IOS_SIM_UDID" screenshot "$EVIDENCE/$1.png" >/dev/null 2>&1; echo "shot $1"; }
m launch;                shot PI-A03-sign-in
m sign-in-wrong;         shot PI-A19-sign-in-wrong-password
m sign-in;               shot recovery-phrase-step
m recover;               shot PI-03-vault
m open-item;             shot PI-04-login-masked
m reveal;                shot PI-04b-login-revealed
m back
m lock
shot PI-02-locked
m unlock;                shot PI-03-vault-after-unlock
m sign-out;              shot signed-out
xcrun simctl uninstall "$IOS_SIM_UDID" $IOS_BUNDLE_ID
[ "$state" = booted-by-us ] && echo "simulator was booted by this script: shut it down with xcrun simctl shutdown $IOS_SIM_UDID" || true
