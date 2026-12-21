#!/usr/bin/env bash
# Shared bits for the ios-*.sh scripts. Source it; do not run it.
# Only ever drives the one simulator below; never `killall`/`pkill` by name.
# The simulator: an iPhone 16 Pro on iOS 26.5 (IOS_SIM_OS, IOS_SIM_NAME to change), made when this Mac has none. The old default
# was an iOS 18 simulator; StoreKit, the keyboard and the sheets behave differently there. IOS_SIM_UDID still wins.
IOS_SIM_OS="${IOS_SIM_OS:-26.5}"
IOS_SIM_NAME="${IOS_SIM_NAME:-iPhone 16 Pro}"
ios_find_sim() {
  local rt="com.apple.CoreSimulator.SimRuntime.iOS-${IOS_SIM_OS//./-}" u
  u="$(xcrun simctl list devices available -j | python3 -I -c '
import json, sys
rt, name = sys.argv[1:3]
for x in json.load(sys.stdin)["devices"].get(rt, []):
    if x["name"] == name and x.get("isAvailable", True): print(x["udid"]); break
' "$rt" "$IOS_SIM_NAME")"
  if [ -z "$u" ]; then
    u="$(xcrun simctl create "$IOS_SIM_NAME" "com.apple.CoreSimulator.SimDeviceType.${IOS_SIM_NAME// /-}" "$rt" 2>/dev/null)" \
      || { echo "no $IOS_SIM_NAME on iOS $IOS_SIM_OS and simctl create failed (is the iOS $IOS_SIM_OS runtime installed?)" >&2; return 1; }
    echo "made $IOS_SIM_NAME on iOS $IOS_SIM_OS: $u" >&2
  fi
  echo "$u"
}
# A failure leaves it empty (the device scripts do not need a simulator); ios_pick_sim then falls back to any iPhone.
if [ -z "${IOS_SIM_UDID:-}" ]; then IOS_SIM_UDID="$(ios_find_sim)" || IOS_SIM_UDID=""; fi
_IOS_LIB_SRC="${BASH_SOURCE[0]:-${(%):-%x}}"   # bash, or zsh when sourced
ROOT="$(cd "$(dirname "$_IOS_LIB_SRC")/.." && pwd -P)"   # absolute, independent of the caller's cwd
# Build variant (ios/project.yml): prod = io.beebeeb.pass.ios, test = io.beebeeb.pass.ios.test with its own app group
# and keychain group. Simulator scripts default to prod; the device scripts set test before sourcing this file.
PASS_VARIANT="${PASS_VARIANT:-prod}"
# Value of a variant setting in ios/project.yml, e.g. `ios_variant_value BB_APP_ID` -> io.beebeeb.pass.ios
ios_variant_value() {
  awk -v k="$1_${PASS_VARIANT}:" '$1 == k { $1 = ""; sub(/^ +/, ""); gsub(/["\047]/, ""); print; exit }' "$ROOT/ios/project.yml"
}
case "$PASS_VARIANT" in prod|test) ;; *) echo "PASS_VARIANT must be prod or test, got $PASS_VARIANT" >&2; return 2 2>/dev/null || exit 2;; esac
IOS_BUNDLE_ID="$(ios_variant_value BB_APP_ID)"
IOS_EXT_ID="$IOS_BUNDLE_ID.autofill"
IOS_APP_GROUP="$(ios_variant_value BB_APP_GROUP)"
[ -n "$IOS_BUNDLE_ID" ] && [ -n "$IOS_APP_GROUP" ] || { echo "no BB_APP_ID_$PASS_VARIANT / BB_APP_GROUP_$PASS_VARIANT in ios/project.yml" >&2; return 2 2>/dev/null || exit 2; }
export PASS_VARIANT MAESTRO_APP_ID="$IOS_BUNDLE_ID"   # ios/maestro/*.yaml: appId: ${MAESTRO_APP_ID}
IOS_DERIVED="$ROOT/ios/build"
# Build configuration: Debug (default; DebugSeed and the 07 watchdog live there) or Release (pass-ios-launch 93 profiling).
IOS_CONFIG="${IOS_CONFIG:-Debug}"
IOS_APP="$IOS_DERIVED/Build/Products/$IOS_CONFIG-iphonesimulator/Beebeeb Pass.app"
IOS_API="${BB_API_BASE:-http://localhost:3001}"

ios_require_localhost() {
  case "$IOS_API" in http://localhost:*|http://127.0.0.1:*) ;; *) echo "dev API must be localhost, got $IOS_API" >&2; exit 2;; esac
  curl -fsS "$IOS_API/health" >/dev/null || { echo "dev API not up at $IOS_API (make dev-native)" >&2; exit 1; }
}

# Boots the simulator if needed; prints "booted-by-us" on stdout when it did, so the caller can shut it down.
ios_boot() {
  if xcrun simctl list devices | grep "$IOS_SIM_UDID" | grep -q Booted; then echo already-booted; else
    xcrun simctl boot "$IOS_SIM_UDID" && xcrun simctl bootstatus "$IOS_SIM_UDID" -b >/dev/null && echo booted-by-us; fi
}

# Picks an existing iPhone simulator when the default UDID is gone (Xcode updates delete them).
ios_pick_sim() {
  [ -z "$IOS_SIM_UDID" ] || ! xcrun simctl list devices available | grep -q "$IOS_SIM_UDID" || return 0
  local u; u="$(xcrun simctl list devices available | grep -E '^ +iPhone ' | head -1 | grep -oE '[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}')"
  [ -n "$u" ] || { echo "no iPhone simulator available" >&2; return 1; }
  echo "simulator $IOS_SIM_UDID is gone; using $u" >&2; IOS_SIM_UDID="$u"
}

ios_build() {
  ios_pick_sim || return 1
  if [ ! -d "$ROOT/target/apple/BeebeebPassFFI.xcframework" ] || [ ! -f "$ROOT/target/apple/swift/beebeeb_pass_uniffi.swift" ]; then
    echo "missing $ROOT/target/apple (xcframework + swift bindings): run scripts/build-apple.sh, or copy target/apple from another checkout (it is gitignored)" >&2
    return 1
  fi
  # Stale-bindings guard: any Rust source of the uniffi crate or the core crate newer than the generated Swift means
  # the bindings no longer match the API (a stale build once stayed green while share_item changed).
  local stale; stale="$(find "$ROOT/crates/beebeeb-pass-uniffi/src" "$ROOT/crates/beebeeb-pass/src" -name '*.rs' -newer "$ROOT/target/apple/swift/beebeeb_pass_uniffi.swift" | head -3)"
  if [ -n "$stale" ]; then
    echo "stale bindings: target/apple is older than these sources; run scripts/build-apple.sh" >&2; echo "$stale" >&2; return 1
  fi
  command -v xcodegen >/dev/null || { echo "xcodegen not installed" >&2; return 1; }
  # Log to a file so the exit status is xcodebuild's own (a pipe through grep hides it), then show the errors.
  local log rc; log="$(mktemp -t ios_build)"
  (cd "$ROOT/ios" && xcodegen >/dev/null && xcodebuild -scheme BeebeebPass -configuration "$IOS_CONFIG" \
    -destination "platform=iOS Simulator,id=$IOS_SIM_UDID" -derivedDataPath build build "API_BASE=$IOS_API/api" "PASS_VARIANT=$PASS_VARIANT" >"$log" 2>&1)
  rc=$?
  grep -E "error:|BUILD (SUCCEEDED|FAILED)" "$log"
  [ "$rc" -eq 0 ] || { echo "ios_build failed (exit $rc); full log: $log" >&2; return "$rc"; }
  rm -f "$log"
}
