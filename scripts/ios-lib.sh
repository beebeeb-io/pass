#!/usr/bin/env bash
# Shared bits for the ios-*.sh scripts. Source it; do not run it.
# Only ever drives the one simulator below; never `killall`/`pkill` by name.
IOS_SIM_UDID="${IOS_SIM_UDID:-E5687133-5645-48E3-86D0-1546B3DFBD33}"   # iPhone 16 Pro
IOS_BUNDLE_ID=io.beebeeb.pass.ios
_IOS_LIB_SRC="${BASH_SOURCE[0]:-${(%):-%x}}"   # bash, or zsh when sourced
ROOT="$(cd "$(dirname "$_IOS_LIB_SRC")/.." && pwd -P)"   # absolute, independent of the caller's cwd
IOS_DERIVED="$ROOT/ios/build"
IOS_APP="$IOS_DERIVED/Build/Products/Debug-iphonesimulator/Beebeeb Pass.app"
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

ios_build() {
  if [ ! -d "$ROOT/target/apple/BeebeebPassFFI.xcframework" ] || [ ! -f "$ROOT/target/apple/swift/beebeeb_pass_uniffi.swift" ]; then
    echo "missing $ROOT/target/apple (xcframework + swift bindings): run scripts/build-apple.sh, or copy target/apple from another checkout (it is gitignored)" >&2
    return 1
  fi
  command -v xcodegen >/dev/null || { echo "xcodegen not installed" >&2; return 1; }
  (cd "$ROOT/ios" && xcodegen >/dev/null && xcodebuild -scheme BeebeebPass \
    -destination "platform=iOS Simulator,id=$IOS_SIM_UDID" -derivedDataPath build build "API_BASE=$IOS_API/api" 2>&1 \
    | grep -E "error:|BUILD (SUCCEEDED|FAILED)" ; exit "${PIPESTATUS[0]}")
}
