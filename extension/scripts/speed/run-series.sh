#!/usr/bin/env bash
# The full speed series, as the epic's real check runs it (local stack up; see board/epics/pass-ext-feel.md):
#   WB_LOCK_WAIT_SEC=3000 scripts/coord/with-lock.sh pass-local-stack -- extension/scripts/speed/run-series.sh <outdir> chrome firefox
# Seeds pf-big (1243 items, 3 vaults) when missing (needs the web vault on PASS_WEB_URL, default :5181), starts the 50 ms delay proxy
# (:3101 -> :3001) and stops it again, runs measure.mjs per browser into <outdir>/<browser>.json|log. Dev builds with BB_E2E=1 and
# BB_API_URL=http://localhost:3101/api must exist (extension: bun run build, bun run build:firefox). Env: SELENIUM_MODULE, FIREFOX_BIN, CHROME_BIN, GECKODRIVER.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"; REPO="$(cd "$HERE/../../.." && pwd)"
OUT="${1:?usage: run-series.sh <outdir> <browser>...}"; shift; mkdir -p "$OUT"
export PATH="$HOME/.bun/bin:$PATH"
if [ ! -f "${SEED:-$HOME/.local/state/pass-local/seed-big.json}" ]; then
  (cd "$REPO/web" && PASS_WEB_URL="${PASS_WEB_URL:-http://localhost:5181}" bun run ../extension/scripts/speed/seed-big.ts) > "$OUT/seed.log" 2>&1; echo "seed rc=$?"
fi
bun run "$HERE/delay-proxy.ts" > "$OUT/proxy.log" 2>&1 &
PX=$!; trap 'kill $PX 2>/dev/null' EXIT; sleep 2
for b in "$@"; do
  node "$HERE/measure.mjs" --browser "$b" --runs 10 --also popup,vault --gap 1000 --autolock 30 --label after --out "$OUT/$b.json" 2>&1 | tee "$OUT/$b.log" | tail -40
done
