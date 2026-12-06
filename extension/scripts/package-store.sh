#!/usr/bin/env bash
# Chrome Web Store package: production build, manifest without "key", zip in extension/store-dist/.
# Usage: scripts/package-store.sh <previous-store-version>   (e.g. 0.0.0 for the first upload)
# Refuses a version that is not higher than <previous>. BB_API_URL / BB_E2E are cleared: production API only.
set -euo pipefail
prev="${1:?usage: package-store.sh <previous-store-version>}"
cd "$(dirname "$0")/.."
ver="$(bun -e 'console.log(JSON.parse(require("fs").readFileSync("manifest.json","utf8")).version)')"
if [ "$(printf '%s\n%s\n' "$prev" "$ver" | sort -V | tail -1)" != "$ver" ] || [ "$prev" = "$ver" ]; then
  echo "refused: version $ver is not higher than $prev" >&2; exit 1
fi
[ -f ../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm_bg.wasm ] || \
  (cd .. && wasm-pack build crates/beebeeb-pass-wasm --target web --release)
env -u BB_API_URL -u BB_E2E bun run build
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
out="store-dist/beebeeb-pass-$ver.zip"
rm -f "$out"
(cd dist && zip -qr -X "../$out" .)
echo "wrote extension/$out"
