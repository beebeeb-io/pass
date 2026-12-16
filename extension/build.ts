import { cp, mkdir, rm } from 'node:fs/promises'
import { checkApiUrl } from './scripts/guard.mjs'

// Dev and test builds need BB_API_URL=<local>; only BB_RELEASE=1 (scripts/package-store.sh) builds the production API.
const { release } = (() => { try { return checkApiUrl() } catch (e) { console.error(`build refused: ${(e as Error).message}`); process.exit(1) } })()

// `--firefox` writes dist-firefox/ from the same sources with a Firefox manifest.
const firefox = process.argv.includes('--firefox')
const out = firefox ? 'dist-firefox' : 'dist'
const pkg = '../crates/beebeeb-pass-wasm/pkg'
await rm(out, { recursive: true, force: true })
await mkdir(out, { recursive: true })
const res = await Bun.build({
  entrypoints: ['src/popup.ts', 'src/vault.ts', 'src/background.ts', 'src/content.ts', 'src/offscreen.ts', 'src/inpage/frame.ts'],
  outdir: out,
  target: 'browser',
  format: 'esm',
  minify: false,
  // Dev builds: BB_API_URL=http://localhost:3001/api (required). Release (BB_RELEASE=1): empty define → the production default in ui.
  // BB_E2E=1 (Playwright only): the prompt shadow root is open so a test can click it. Production builds leave it closed.
  define: { BB_API_URL: JSON.stringify(release ? '' : process.env.BB_API_URL!), BB_E2E: JSON.stringify(process.env.BB_E2E ? '1' : '') },
})
// The MAIN-world hook runs in the page: an IIFE, so none of its top-level names become page globals.
// external-bridge is a content script (a classic script, no export allowed), so it is an IIFE too.
const main = await Bun.build({
  entrypoints: ['src/passkeys-main.ts', 'src/external-bridge.ts'], outdir: out, target: 'browser', format: 'iife', minify: false,
  define: { BB_API_URL: JSON.stringify(release ? '' : process.env.BB_API_URL!), BB_E2E: JSON.stringify(process.env.BB_E2E ? '1' : '') },
})
if (!res.success || !main.success) {
  for (const l of [...res.logs, ...main.logs]) console.error(l)
  process.exit(1)
}
// A dev API origin gets its host permission in the built manifest only; the committed manifest stays production-only.
const manifest = JSON.parse(await Bun.file('manifest.json').text())
if (!release) {
  // Dev only: the page policy may also reach the dev API.
  manifest.content_security_policy.extension_pages = manifest.content_security_policy.extension_pages.replace("connect-src 'self'", `connect-src 'self' ${new URL(process.env.BB_API_URL!).origin} ${new URL(process.env.BB_API_URL!).origin.replace(/^http/, 'ws')}`)
  manifest.host_permissions.push(`${new URL(process.env.BB_API_URL!).origin}/*`)
  // Dev only: the local web app may say hello too.
  manifest.externally_connectable.matches.push('http://localhost/*', 'http://127.0.0.1/*')
}
// Production drops the local-origin matches; only a dev build keeps them.
if (release) {
  const local = (m: string) => /^https?:\/\/(localhost|127\.0\.0\.1)([:/]|$)/.test(m)
  for (const c of manifest.content_scripts) c.matches = c.matches.filter((m: string) => !local(m))
  for (const w of manifest.web_accessible_resources) w.matches = w.matches.filter((m: string) => !local(m))
}
// Chrome only: the offscreen clipboard document. No clipboardRead (it changes the install warning and disables the extension on update).
if (!firefox) { manifest.permissions.push('offscreen'); manifest.minimum_chrome_version = '116' }
if (firefox) {
  delete manifest.key
  // The bridge content script answers the page's hello; it runs on the same origins externally_connectable listed.
  manifest.content_scripts.push({ matches: manifest.externally_connectable.matches, js: ['external-bridge.js'], run_at: 'document_start' })
  delete manifest.externally_connectable
  for (const r of manifest.web_accessible_resources) delete r.use_dynamic_url
  manifest.background = { scripts: ['background.js'], type: 'module' }
  manifest.browser_specific_settings = { gecko: { id: 'pass@beebeeb.io', strict_min_version: '128.0', data_collection_permissions: { required: ['none'] } } }
}
await Bun.write(`${out}/manifest.json`, JSON.stringify(manifest, null, 2))
for (const f of firefox ? ['popup.html', 'popup.css', 'inpage.html', 'inpage.css'] : ['popup.html', 'popup.css', 'inpage.html', 'inpage.css', 'offscreen.html']) await cp(f, `${out}/${f}`)
// Shared styles and fonts come from ui/ (flat, so base.css finds fonts/).
for (const f of new Bun.Glob('*.css').scanSync('../ui/styles')) await cp(`../ui/styles/${f}`, `${out}/${f}`)
// vault.html links every shared sheet, as the web shell does (base first, the rest sorted).
const sheets = [...new Bun.Glob('*.css').scanSync('../ui/styles')].sort((a, b) => (a === 'base.css' ? -1 : b === 'base.css' ? 1 : a.localeCompare(b)))
const vaultHtml = (await Bun.file('vault.html').text()).replace('<!--STYLES-->', sheets.map((f) => `<link rel="stylesheet" href="${f}">`).join(''))
await Bun.write(`${out}/vault.html`, vaultHtml)
await cp('icons', `${out}/icons`, { recursive: true })
await cp('../ui/fonts', `${out}/fonts`, { recursive: true })
await cp(`${pkg}/beebeeb_pass_wasm_bg.wasm`, `${out}/beebeeb_pass_wasm_bg.wasm`)
console.log(`built ${out}/`)
