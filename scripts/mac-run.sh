#!/usr/bin/env bash
# Build and launch a debug Beebeeb Pass on this Mac, against the local dev API (make dev-native) by default.
#   scripts/mac-run.sh            build + launch
#   BEEBEEB_API=http://localhost:3001 BEEBEEB_PASS_DIR=/tmp/pass-dev scripts/mac-run.sh
# Rune pins Rust 1.99.x in its own rust-toolchain.toml; set PASS_TOOLCHAIN=1.99.1 if the default stable is older
# and the build says so (rustup installs it).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export BEEBEEB_API="${BEEBEEB_API:-http://localhost:3001}"
export BEEBEEB_PASS_DIR="${BEEBEEB_PASS_DIR:-${TMPDIR:-/tmp}/beebeeb-pass-dev}"
tc=()
[ -n "${PASS_TOOLCHAIN:-}" ] && tc=("+$PASS_TOOLCHAIN")
cargo "${tc[@]}" build -p beebeeb-pass-desktop --locked
echo "Launching against $BEEBEEB_API, data in $BEEBEEB_PASS_DIR"
exec target/debug/beebeeb-pass
