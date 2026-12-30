#!/usr/bin/env bash
# Store package (Chrome Web Store, Microsoft Edge Add-ons): production build, manifest without "key", zip in
# extension/store-dist/. Same build and checks for both; only the zip name differs.
# Usage: scripts/package-store.sh <previous-store-version>   (e.g. 0.0.0 for the first upload)
#   STORE=chrome (default) -> beebeeb-pass-<ver>.zip      STORE=edge -> beebeeb-pass-edge-<ver>.zip
# (bun run package:store <prev> / bun run package:edge <prev>)
# Refuses a version that is not higher than <previous>. BB_RELEASE=1 and the production URL are set here (and only here); BB_E2E is cleared.
set -euo pipefail
prev="${1:?usage: package-store.sh <previous-store-version>}"
store="${STORE:-chrome}"
case "$store" in chrome | edge) ;; *) echo "STORE must be chrome or edge" >&2; exit 1 ;; esac
cd "$(dirname "$0")/.."
ver="$(bun -e 'console.log(JSON.parse(require("fs").readFileSync("manifest.json","utf8")).version)')"
if [ "$(printf '%s\n%s\n' "$prev" "$ver" | sort -V | tail -1)" != "$ver" ] || [ "$prev" = "$ver" ]; then
  echo "refused: version $ver is not higher than $prev" >&2; exit 1
fi
[ -f ../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm_bg.wasm ] || \
  (cd .. && CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 wasm-pack build crates/beebeeb-pass-wasm --target web --release)
env -u BB_E2E BB_RELEASE=1 BB_API_URL=https://api.beebeeb.io/api bun run build
bun -e '
const fs = require("fs")
const m = JSON.parse(fs.readFileSync("dist/manifest.json", "utf8"))
delete m.key
fs.writeFileSync("dist/manifest.json", JSON.stringify(m, null, 2))
const s = JSON.stringify(m)
if (m.key || /localhost|127\.0\.0\.1/.test(s)) { console.error("manifest still has key or a local origin"); process.exit(1) }
if (JSON.stringify(m.host_permissions) !== JSON.stringify(["https://api.beebeeb.io/*"])) { console.error("host_permissions is not production only"); process.exit(1) }
'
mkdir -p store-dist
if [ "$store" = edge ]; then out="store-dist/beebeeb-pass-edge-$ver.zip"; else out="store-dist/beebeeb-pass-$ver.zip"; fi
rm -f "$out"
if command -v zip >/dev/null 2>&1; then
  (cd dist && zip -qr -X "../$out" .)
else
  # no zip (e.g. bb-build-linux): python3's zipfile, files sorted, manifest.json at the zip root
  python3 - "$out" <<'PY'
import os, sys, zipfile
out = sys.argv[1]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for root, dirs, files in os.walk("dist"):
        dirs.sort()
        for f in sorted(files):
            p = os.path.join(root, f)
            z.write(p, os.path.relpath(p, "dist"))
PY
fi
echo "wrote extension/$out"
