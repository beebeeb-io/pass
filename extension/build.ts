import { cp, mkdir, rm } from 'node:fs/promises'

const pkg = '../crates/beebeeb-pass-wasm/pkg'
await rm('dist', { recursive: true, force: true })
await mkdir('dist', { recursive: true })
const res = await Bun.build({
  entrypoints: ['src/popup.ts', 'src/vault.ts', 'src/background.ts', 'src/content.ts'],
  outdir: 'dist',
  target: 'browser',
  format: 'esm',
  minify: false,
  // Dev builds only: BB_API_URL=http://localhost:3001/api. Unset → production API.
  // BB_E2E=1 (Playwright only): the prompt shadow root is open so a test can click it. Production builds leave it closed.
  define: { BB_API_URL: JSON.stringify(process.env.BB_API_URL ?? ''), BB_E2E: JSON.stringify(process.env.BB_E2E ? '1' : '') },
})
// The MAIN-world hook runs in the page: an IIFE, so none of its top-level names become page globals.
const main = await Bun.build({
  entrypoints: ['src/passkeys-main.ts'], outdir: 'dist', target: 'browser', format: 'iife', minify: false,
  define: { BB_API_URL: JSON.stringify(process.env.BB_API_URL ?? ''), BB_E2E: JSON.stringify(process.env.BB_E2E ? '1' : '') },
})
if (!res.success || !main.success) {
  for (const l of [...res.logs, ...main.logs]) console.error(l)
  process.exit(1)
}
// A dev API origin gets its host permission in the built manifest only; the committed manifest stays production-only.
const manifest = JSON.parse(await Bun.file('manifest.json').text())
if (process.env.BB_API_URL) {
  // Dev only: the page policy may also reach the dev API.
  manifest.content_security_policy.extension_pages = manifest.content_security_policy.extension_pages.replace("connect-src 'self'", `connect-src 'self' ${new URL(process.env.BB_API_URL).origin} ${new URL(process.env.BB_API_URL).origin.replace(/^http/, 'ws')}`)
  manifest.host_permissions.push(`${new URL(process.env.BB_API_URL).origin}/*`)
  // Dev only: the local web app may say hello too.
  manifest.externally_connectable.matches.push('http://localhost/*', 'http://127.0.0.1/*')
}
// Production drops the local-origin matches; only a dev (BB_API_URL) or e2e (BB_E2E) build keeps them.
if (!process.env.BB_API_URL && !process.env.BB_E2E) {
  const local = (m: string) => /^https?:\/\/(localhost|127\.0\.0\.1)([:/]|$)/.test(m)
  for (const c of manifest.content_scripts) c.matches = c.matches.filter((m: string) => !local(m))
  for (const w of manifest.web_accessible_resources) w.matches = w.matches.filter((m: string) => !local(m))
}
await Bun.write('dist/manifest.json', JSON.stringify(manifest, null, 2))
for (const f of ['popup.html', 'popup.css']) await cp(f, `dist/${f}`)
// Shared styles and fonts come from ui/ (flat, so base.css finds fonts/).
for (const f of new Bun.Glob('*.css').scanSync('../ui/styles')) await cp(`../ui/styles/${f}`, `dist/${f}`)
// vault.html links every shared sheet, as the web shell does (base first, the rest sorted).
const sheets = [...new Bun.Glob('*.css').scanSync('../ui/styles')].sort((a, b) => (a === 'base.css' ? -1 : b === 'base.css' ? 1 : a.localeCompare(b)))
const vaultHtml = (await Bun.file('vault.html').text()).replace('<!--STYLES-->', sheets.map((f) => `<link rel="stylesheet" href="${f}">`).join(''))
await Bun.write('dist/vault.html', vaultHtml)
await cp('icons', 'dist/icons', { recursive: true })
await cp('../ui/fonts', 'dist/fonts', { recursive: true })
await cp(`${pkg}/beebeeb_pass_wasm_bg.wasm`, 'dist/beebeeb_pass_wasm_bg.wasm')
console.log('built dist/')
