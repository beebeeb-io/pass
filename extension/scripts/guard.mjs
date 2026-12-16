// Dev builds never reach production (incident 12-16). Used by build.ts (checkApiUrl) and by every harness that loads a build
// (assertLocalBuild: reads the BUILT bundle's API base and aborts before a browser starts). Plain ESM: bun and node both run it.
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { join } from 'node:path'

export const PROD_API = 'https://api.beebeeb.io/api'
/** localhost / 127.0.0.1 / ::1, plus BB_LOCAL_HOSTS (comma list: the the CI host stack host). */
export function isLocalHost(host) {
  const extra = (process.env.BB_LOCAL_HOSTS ?? '').split(',').map((s) => s.trim()).filter(Boolean)
  return ['localhost', '127.0.0.1', '[::1]', ...extra].includes(host)
}
export function isLocalUrl(u) {
  try { return isLocalHost(new URL(u).hostname.replace(/^(::1)$/, '[::1]')) || isLocalHost(new URL(u).host.split(':')[0]) } catch { return false }
}

/** Build-time rule. Release (BB_RELEASE=1): BB_API_URL unset or the production URL. Otherwise BB_API_URL is required and must be local. */
export function checkApiUrl(env = process.env) {
  const url = env.BB_API_URL ?? ''
  if (env.BB_RELEASE === '1') {
    if (url && url !== PROD_API) throw new Error(`BB_RELEASE=1 builds the production API only; BB_API_URL=${url} is not ${PROD_API}`)
    if (env.BB_E2E) throw new Error('BB_RELEASE=1 and BB_E2E are exclusive')
    return { release: true, api: PROD_API }
  }
  if (!url) throw new Error('BB_API_URL is required for a dev or test build (e.g. http://localhost:3001/api); production builds need BB_RELEASE=1')
  if (!isLocalUrl(url)) throw new Error(`refusing a non-local BB_API_URL (${url}) without BB_RELEASE=1`)
  return { release: false, api: url }
}

function* jsFiles(dir, depth = 0) {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n)
    const s = statSync(p)
    if (s.isDirectory()) { if (depth < 2) yield* jsFiles(p, depth + 1) } else if (/\.m?js$/.test(n)) yield p
  }
}

/** Throws unless every API base inside the built bundle in `dir` is local. Call before launching any browser. */
export function assertLocalBuild(dir) {
  if (!dir || !existsSync(dir)) throw new Error(`guard: build dir ${dir} does not exist`)
  const bad = []
  let found = 0
  for (const f of jsFiles(dir)) {
    const code = readFileSync(f, 'utf8')
    if (/api\.beebeeb\.io/.test(code)) bad.push(`${f}: contains api.beebeeb.io`)
    for (const m of code.matchAll(/\bAPI_URL\s*=\s*"(https?:\/\/[^"]+)"/g)) { found++; if (!isLocalUrl(m[1])) bad.push(`${f}: API_URL=${m[1]}`) }
  }
  if (existsSync(join(dir, 'background.js')) && !found && !bad.length) bad.push(`${dir}: no API_URL found in the bundle (not a dev build?)`)
  if (bad.length) throw new Error(`GUARD: ${dir} points at a non-local API; refusing to launch a browser.\n  ${bad.join('\n  ')}\n  Rebuild with BB_API_URL=http://localhost:3001/api`)
  return dir
}

// CLI: node guard.mjs <dir>...
if (import.meta.url === `file://${process.argv[1]}`) {
  try { for (const d of process.argv.slice(2)) assertLocalBuild(d) } catch (e) { console.error(e.message); process.exit(1) }
}
