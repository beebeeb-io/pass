// Static bundle -> dist/: index.html, assets/app-<hash>.{js,css}, assets/beebeeb_pass_wasm_bg-<hash>.wasm,
// fonts/, favicon.svg, robots.txt. Defines BB_API_URL, BB_WASM_URL, BB_VERSION, PASS_EXT_{CHROME,EDGE}_{ID,URL}. No inline script or style.
import { cp, mkdir, rm, readdir } from 'node:fs/promises'
import { existsSync } from 'node:fs'

const pkg = '../crates/beebeeb-pass-wasm/pkg'
const wasmSrc = `${pkg}/beebeeb_pass_wasm_bg.wasm`
if (!existsSync(wasmSrc)) {
  console.error(`wasm pkg missing (${pkg}). Build it from the repo root:\n  wasm-pack build crates/beebeeb-pass-wasm --target web`)
  process.exit(1)
}

const out = process.env.PASS_WEB_DIST ?? 'dist'
const hash = (b: string | Uint8Array) => Bun.hash(b).toString(16).padStart(16, '0').slice(0, 10)
const sha = (() => {
  try { return Bun.spawnSync(['git', 'rev-parse', '--short', 'HEAD']).stdout.toString().trim() || 'dev' } catch { return 'dev' }
})()

await rm(out, { recursive: true, force: true })
await mkdir(`${out}/assets`, { recursive: true })
const tmp = `.build-${out.replace(/[^\w]/g, '_')}` // per out dir: two serves of one worktree can build at once
await rm(tmp, { recursive: true, force: true })

// wasm first: its hashed path is a build define.
const wasmBytes = new Uint8Array(await Bun.file(wasmSrc).arrayBuffer())
const wasmName = `beebeeb_pass_wasm_bg-${hash(wasmBytes)}.wasm`
await Bun.write(`${out}/assets/${wasmName}`, wasmBytes)

// No API default: a dev or test build needs a local BB_API_URL; only BB_RELEASE=1 (the production image) builds the production API (incident 12-16).
const apiUrl = (() => {
  const u = process.env.BB_API_URL ?? ''
  if (process.env.BB_RELEASE === '1') { if (u && u !== 'https://api.beebeeb.io/api') throw new Error(`BB_RELEASE=1 builds the production API only, not ${u}`); return 'https://api.beebeeb.io/api' }
  if (!u) throw new Error('BB_API_URL is required (e.g. http://localhost:3001/api); production builds need BB_RELEASE=1')
  if (!['localhost', '127.0.0.1', '[::1]', ...(process.env.BB_LOCAL_HOSTS ?? '').split(',').filter(Boolean)].includes(new URL(u).hostname)) throw new Error(`refusing a non-local BB_API_URL (${u}) without BB_RELEASE=1`)
  return u
})()
const devId = process.env.BB_DEV ? 'jakpgmdokgefemkokciimljinncamiej' : ''
// Release builds (no BB_DEV) detect 'installed' with the ID of the browser's own store; dev/e2e builds keep the manifest-key ID.
const chromeStoreId = 'bgeoohifkjnkofoldimneekfmdffebib'
const edgeStoreId = 'hkcbdgjbhpicekpkhdagjpbjbjmneobo'
const res = await Bun.build({
  entrypoints: ['src/main.ts'],
  outdir: tmp,
  naming: '[name].[ext]',
  target: 'browser',
  format: 'esm',
  minify: true,
  define: {
    BB_API_URL: JSON.stringify(apiUrl),
    BB_WASM_URL: JSON.stringify(`/assets/${wasmName}`),
    BB_VERSION: JSON.stringify(sha),
    // Store listings of the browser extension. Empty url = not published: no onboarding step, no Settings link.
    // A dev build (BB_DEV=1; BB_API_URL alone does not count, the production image sets it) defaults the IDs to the extension's manifest-key ID; a release build defaults them to the store IDs.
    PASS_EXT_CHROME_ID: JSON.stringify(process.env.PASS_EXT_CHROME_ID ?? (process.env.BB_DEV ? devId : chromeStoreId)),
    PASS_EXT_CHROME_URL: JSON.stringify(process.env.PASS_EXT_CHROME_URL ?? 'https://chromewebstore.google.com/detail/bgeoohifkjnkofoldimneekfmdffebib'),
    PASS_EXT_EDGE_ID: JSON.stringify(process.env.PASS_EXT_EDGE_ID ?? (process.env.BB_DEV ? devId : edgeStoreId)),
    PASS_EXT_EDGE_URL: JSON.stringify(process.env.PASS_EXT_EDGE_URL ?? 'https://microsoftedge.microsoft.com/addons/detail/hkcbdgjbhpicekpkhdagjpbjbjmneobo'),
  },
})
if (!res.success) {
  for (const l of res.logs) console.error(l)
  process.exit(1)
}
const js = await Bun.file(`${tmp}/main.js`).text()
const jsName = `app-${hash(js)}.js`
await Bun.write(`${out}/assets/${jsName}`, js)
await rm(tmp, { recursive: true, force: true })

// CSS: base first, then the rest; font urls point at /fonts.
const files = (await readdir('../ui/styles')).filter((f) => f.endsWith('.css')).sort((a, b) => (a === 'base.css' ? -1 : b === 'base.css' ? 1 : a.localeCompare(b)))
let css = ''
for (const f of files) css += (await Bun.file(`../ui/styles/${f}`).text()) + '\n'
css = css.replace(/url\((['"]?)fonts\//g, 'url($1/fonts/')
const cssName = `app-${hash(css)}.css`
await Bun.write(`${out}/assets/${cssName}`, css)

const rawHtml = await Bun.file('index.html').text()
if (!rawHtml.includes('/assets/app.wasm')) throw new Error('index.html must preload /assets/app.wasm')
const html = rawHtml.replace('/assets/app.js', `/assets/${jsName}`).replace('/assets/app.css', `/assets/${cssName}`).replace('/assets/app.wasm', `/assets/${wasmName}`)
await Bun.write(`${out}/index.html`, html)
await cp('public', out, { recursive: true })
await cp('../ui/fonts', `${out}/fonts`, { recursive: true })

// nginx serves the .gz beside each file (gzip_static), including through a proxy.
const gzip = async (p: string) => Bun.write(`${p}.gz`, Bun.gzipSync(await Bun.file(p).bytes(), { level: 9 }))
await gzip(`${out}/index.html`)
for (const f of await readdir(`${out}/assets`)) if (/\.(js|css|wasm)$/.test(f)) await gzip(`${out}/assets/${f}`)
console.log(`built ${out}/ (${sha}): ${jsName} ${cssName} ${wasmName}`)
