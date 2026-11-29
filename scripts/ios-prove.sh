#!/usr/bin/env bash
# Proof run on the simulator against the localhost dev API: sign in, unlock with the recovery phrase, lock,
# unlock with the password, open a login, reveal, sign out. The app opens on Welcome; "Sign in" there leads to the form. A simctl screenshot per screen goes to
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
# One line per flow in run order goes to $EVIDENCE/results.md (PASS <flow> | FAIL <flow>: <step>), then
# "FLOWS <n> PASS <p> FAIL <f>". The first failing flow stops the run: its screen is kept as FAIL-<flow>.png, the app
# is uninstalled and the script exits 1. Maestro's own output stays in a temp file (it can hold the typed values), and
# its debug output (maestro.log and commands-*.json, which hold every typed value including the phrase) goes to a temp
# dir instead of the default ~/.maestro/tests; the EXIT trap removes both.
RESULTS="$EVIDENCE/results.md"; : >"$RESULTS"
MLOG="$(mktemp -t ios_prove)"; MDBG="$(mktemp -d -t ios_prove_dbg)"; trap 'rm -rf "$MLOG" "$MDBG"' EXIT
n=0; pass=0
shot() { sleep 1; xcrun simctl io "$IOS_SIM_UDID" screenshot "$EVIDENCE/$1.png" >/dev/null 2>&1; echo "shot $1"; }
m() {
  n=$((n+1))
  if maestro --udid "$IOS_SIM_UDID" test --debug-output "$MDBG" -e EMAIL="$EMAIL" -e PASSWORD="$PASSWORD" -e PHRASE="$PHRASE" "$ROOT/ios/maestro/$1.yaml" >"$MLOG" 2>&1; then
    pass=$((pass+1)); echo "PASS $1" | tee -a "$RESULTS"; return 0
  fi
  local step; step="$(sed $'s/\033\\[[0-9;]*m//g' "$MLOG" | grep -E 'FAILED|❌' | head -1 | sed -E 's/^[^A-Za-z]*//; s/\.* *FAILED.*$//' || true)"
  # Never a typed value in the results: each one is replaced by its name.
  step="${step//"$PHRASE"/<phrase>}"; step="${step//"$PASSWORD"/<password>}"; step="${step//"$EMAIL"/<email>}"
  echo "FAIL $1: ${step:-no failing step in the maestro output}" | tee -a "$RESULTS"
  shot "FAIL-$1"
  echo "FLOWS $n PASS $pass FAIL $((n-pass))" | tee -a "$RESULTS"
  xcrun simctl uninstall "$IOS_SIM_UDID" $IOS_BUNDLE_ID || true
  exit 1
}
# Shot names say what is on screen: the app opens on Welcome; sign-in-wrong taps through to the sign-in form (PI-A03).
m launch;                shot welcome
m sign-in-wrong;         shot PI-A19-sign-in-wrong-password
m sign-in;               shot recovery-phrase-step
m recover;               shot PI-03-vault
m open-item;             shot PI-04-login-masked
m reveal;                shot PI-04b-login-revealed
m back
m lock
shot PI-02-locked
m unlock;                shot PI-03-vault-after-unlock
m sign-out;              shot signed-out-sign-in
echo "FLOWS $n PASS $pass FAIL $((n-pass))" | tee -a "$RESULTS"
xcrun simctl uninstall "$IOS_SIM_UDID" $IOS_BUNDLE_ID
[ "$state" = booted-by-us ] && echo "simulator was booted by this script: shut it down with xcrun simctl shutdown $IOS_SIM_UDID" || true
