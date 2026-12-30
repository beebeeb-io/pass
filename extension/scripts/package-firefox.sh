#!/usr/bin/env bash
# Firefox add-on (AMO) package: production build (BB_RELEASE=1, production API only), zipped as
# extension/store-dist/beebeeb-pass-firefox-<ver>.zip. Inside a git checkout it also writes the SOURCE zip AMO requires for
# bundled code (beebeeb-pass-firefox-<ver>-source.zip, with a BUILD.md). The source zip holds this same script, so a reviewer
# runs `bun run package:firefox` from its extension/ folder and gets a byte-identical add-on zip (no .git there: source step skipped).
# Usage: bun run package:firefox   (from extension/)
set -euo pipefail
cd "$(dirname "$0")/.."
root="$(cd .. && pwd)"
ver="$(bun -e 'console.log(JSON.parse(require("fs").readFileSync("manifest.json","utf8")).version)')"
mkdir -p store-dist
addon="store-dist/beebeeb-pass-firefox-$ver.zip"
src="store-dist/beebeeb-pass-firefox-$ver-source.zip"

# Same bytes on any machine: strip build paths from the wasm, pin the zip timestamps.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$root=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup"
rm -rf "$root/crates/beebeeb-pass-wasm/pkg"
(cd "$root" && CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 wasm-pack build crates/beebeeb-pass-wasm --target web --release)
bun install --frozen-lockfile
env -u BB_E2E -u BB_API_URL BB_RELEASE=1 bun run build.ts --firefox
bun -e '
const fs = require("fs")
const m = JSON.parse(fs.readFileSync("dist-firefox/manifest.json", "utf8"))
const s = JSON.stringify(m)
if (m.key || /localhost|127\.0\.0\.1/.test(s)) { console.error("manifest has a key or a local origin"); process.exit(1) }
if (JSON.stringify(m.host_permissions) !== JSON.stringify(["https://api.beebeeb.io/*"])) { console.error("host_permissions is not production only"); process.exit(1) }
if (JSON.stringify(m.browser_specific_settings?.gecko?.data_collection_permissions) !== JSON.stringify({ required: ["none"] })) { console.error("data_collection_permissions is not required:none"); process.exit(1) }
'
rm -f "$addon"
# zip with fixed timestamps and sorted entries (shared by both zips)
zipdir() { python3 -I - "$1" "$2" <<'PY'
import os, sys, zipfile
out, base = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for r, dirs, files in os.walk(base):
        dirs.sort()
        for f in sorted(files):
            p = os.path.join(r, f)
            zi = zipfile.ZipInfo(os.path.relpath(p, base).replace(os.sep, "/"), (1980, 1, 1, 0, 0, 0))
            zi.external_attr = (0o755 if os.access(p, os.X_OK) else 0o644) << 16
            zi.compress_type = zipfile.ZIP_DEFLATED
            with open(p, "rb") as fh:
                z.writestr(zi, fh.read(), compresslevel=9)
PY
}
zipdir "$addon" dist-firefox
echo "wrote extension/$addon  sha256 $(shasum -a 256 "$addon" | cut -d' ' -f1)"

# Source zip (only where the git checkout is).
if [ -e "$root/.git" ]; then
  tmp="$(mktemp -d "${TMPDIR:-/var/tmp}/pef-src.XXXXXX")"
  trap 'rm -rf "$tmp"' EXIT
  git -C "$root" archive --format=tar HEAD Cargo.toml Cargo.lock README.md crates desktop extension ui | tar -x -C "$tmp"
  cat > "$tmp/BUILD.md" <<EOF
# Building Beebeeb Pass for Firefox $ver from source

Output: \`extension/store-dist/beebeeb-pass-firefox-$ver.zip\`, byte-identical to the uploaded add-on
(compare with \`shasum -a 256\`).

Tools (versions used for the uploaded build):
- Bun $(bun --version) (https://bun.sh)
- Rust $(rustc --version | cut -d' ' -f2) with the wasm32-unknown-unknown target (rustup target add wasm32-unknown-unknown)
- wasm-pack $(wasm-pack --version | cut -d' ' -f2) (cargo install wasm-pack --locked; it fetches wasm-bindgen and wasm-opt itself)
- Python 3 (zip step), macOS or Linux, network access (crates.io, github.com/beebeeb-io/core, npm)

Steps:
\`\`\`
cd extension
bun run package:firefox
\`\`\`
That script (extension/scripts/package-firefox.sh) does: \`CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 wasm-pack build crates/beebeeb-pass-wasm --target web --release\` (Rust sources in
crates/, Cargo.lock pins every crate), \`bun install --frozen-lockfile\` (extension/bun.lock), then
\`BB_RELEASE=1 bun run build.ts --firefox\` (production API https://api.beebeeb.io/api only; bundles extension/src and
ui/src with Bun.build, unminified), then zips dist-firefox/ with fixed timestamps and sorted entries.

Notes: ui/ and extension/ are the only JavaScript sources; nothing is minified or obfuscated. The wasm module
(beebeeb_pass_wasm_bg.wasm) comes from the Rust crates. Build paths are stripped with --remap-path-prefix.
EOF
  rm -f "$src"
  zipdir "$src" "$tmp"
  echo "wrote extension/$src"
fi
