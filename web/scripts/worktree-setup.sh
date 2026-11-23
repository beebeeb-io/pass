#!/usr/bin/env bash
# Makes a fresh Pass worktree runnable: links the git-ignored wasm pkg and installs node_modules. Idempotent.
#   bash web/scripts/worktree-setup.sh
# Env: PASS_WASM_PKG (wasm pkg to link, default ~/code/beebeeb.io/repos/pass/crates/beebeeb-pass-wasm/pkg).
set -euo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
export PATH="$HOME/.bun/bin:$PATH"
PKG_SRC="${PASS_WASM_PKG:-$HOME/code/beebeeb.io/repos/pass/crates/beebeeb-pass-wasm/pkg}"
PKG="$REPO/crates/beebeeb-pass-wasm/pkg"
if [ -e "$PKG/beebeeb_pass_wasm_bg.wasm" ]; then
  echo "wasm pkg: present"
elif [ -f "$PKG_SRC/beebeeb_pass_wasm_bg.wasm" ]; then
  [ -L "$PKG" ] && rm "$PKG"
  ln -s "$PKG_SRC" "$PKG"; echo "wasm pkg: linked $PKG_SRC"
else
  echo "wasm pkg missing and $PKG_SRC has none; build it: wasm-pack build crates/beebeeb-pass-wasm --target web" >&2; exit 1
fi
for d in ui web extension; do
  [ -f "$REPO/$d/package.json" ] || continue
  if [ -d "$REPO/$d/node_modules" ]; then echo "$d: node_modules present"; else (cd "$REPO/$d" && bun install --frozen-lockfile); fi
done
