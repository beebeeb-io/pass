#!/usr/bin/env bash
# Creates a throwaway @beebeeb.io account on the localhost dev API with a vault of sample logins, by running the
# Debug app's seed mode on the simulator. Prints "email password" and the 12-word phrase file path.
#   BB_API_LOG=/path/to/api.log scripts/ios-seed.sh
# The dev API must allow signup from apps (BB_SIGNUP_IN_APPS=1) and print its mail to BB_API_LOG (console backend,
# RUST_LOG=info); the script copies the 8-digit signup code from there to the app. BB_API_BASE picks the API.
set -euo pipefail
IOS_CONFIG=Debug   # the seed mode (DebugSeed) is Debug-only, whatever the caller builds for the run
. "$(dirname "$0")/ios-lib.sh"
ios_require_localhost
ios_build
state=$(ios_boot)
xcrun simctl install "$IOS_SIM_UDID" "$IOS_APP"
email="pass-ios-$(date +%s)@beebeeb.io"; password="pass-ios-$(openssl rand -hex 6)"
out="$(xcrun simctl get_app_container "$IOS_SIM_UDID" $IOS_BUNDLE_ID data)/tmp/seed.txt"
codefile="$(dirname "$out")/seed-code.txt"; rm -f "$out" "$codefile"
SIMCTL_CHILD_BB_SEED_EMAIL="$email" SIMCTL_CHILD_BB_SEED_PASSWORD="$password" SIMCTL_CHILD_BB_SEED_OUT="$out" \
  SIMCTL_CHILD_BB_SEED_CODE_FILE="$codefile" SIMCTL_CHILD_BB_SEED_COUNT="${BB_SEED_COUNT:-}" SIMCTL_CHILD_BB_API_BASE="$IOS_API/api" xcrun simctl launch --terminate-running-process "$IOS_SIM_UDID" $IOS_BUNDLE_ID >/dev/null
if [ -n "${BB_API_LOG:-}" ]; then
  for _ in $(seq 60); do
    code=$(sed 's/\x1b\[[0-9;]*m//g' "$BB_API_LOG" | grep -E "^[^a-zA-Z]*[0-9]{8}[^0-9]*$|code.*[0-9]{8}" | grep -oE "[0-9]{8}" | tail -1 || true)
    [ -n "$code" ] && { echo "$code" > "$codefile"; break; }; sleep 1
  done
fi
for _ in $(seq "${BB_SEED_WAIT:-90}"); do [ -s "$out" ] && break; sleep 1; done
cat "$out"
echo "email: $email"; echo "password: $password"; echo "simulator: $state"
grep -q '^phrase:' "$out"
