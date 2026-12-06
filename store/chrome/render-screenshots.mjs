// Store screenshots (1280x800) from the REAL built popup (extension/dist) with demo data: the service worker is
// replaced by a canned message stub, so no account, no network and no vault are involved.
// Usage: PLAYWRIGHT_MODULE=<dir>/node_modules/playwright/index.mjs node store/chrome/render-screenshots.mjs
//   (run `cd extension && bun run build` first; playwright install recipe: see the lead's notes, any 1.5x works)
import http from 'node:http'
import { readFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright')
const here = path.dirname(fileURLToPath(import.meta.url))
const dist = path.resolve(here, '../../extension/dist')
const out = path.join(here, 'screenshots')
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.wasm': 'application/wasm', '.png': 'image/png' }
const srv = http.createServer(async (q, r) => {
  try { const p = path.join(dist, new URL(q.url, 'http://x').pathname.replace(/^\/$/, '/popup.html')); r.setHeader('content-type', types[path.extname(p)] ?? 'text/plain'); r.end(await readFile(p)) }
  catch { r.statusCode = 404; r.end() }
}).listen(0)
const base = `http://127.0.0.1:${srv.address().port}`

const now = Date.now()
const mk = (id, title, user, url, extra = {}) => ({ id, revision: 1, item: { type: 'login', title, urls: [url], notes: '', created: now, updated: now,
  fields: [{ id: 'u', label: 'Username', kind: 'text', value: user }, { id: 'p', label: 'Password', kind: 'password', value: 'demo-only-not-a-secret' }], ...extra } })
const rows = [
  mk('1', 'GitHub', 'maya@example.com', 'https://github.com/login'),
  mk('2', 'GitHub (work)', 'maya.dev@example.com', 'https://github.com/login'),
  mk('3', 'Mollie', 'maya@example.com', 'https://my.mollie.com', { totp: 'JBSWY3DPEHPK3PXP' }),
  mk('4', 'Notion', 'maya@example.com', 'https://notion.so'),
  mk('5', 'Scaleway', 'maya@example.com', 'https://console.scaleway.com'),
  mk('6', 'Wise', 'maya@example.com', 'https://wise.com', { totp: 'JBSWY3DPEHPK3PXP' }),
]
const stub = ({ rows, tab }) => {
  const R = {
    state: 'unlocked', email: 'maya@example.com', vaults: [{ id: 'v1', role: 'owner', revision: 1, name: 'Personal', icon: 'key' }],
    items: rows, lastUsed: { 3: { 'my.mollie.com': Date.now() - 3600e3 } }, pickTarget: { host: 'github.com', url: tab },
    healthReport: { weak: [], reused: [], old: [], breached: [], total: rows.length }, getSetting: null,
    totp: { code: '493021', remaining: 21, period: 30 }, generate: 'orchid-lantern-tidal-moss-plume', strength: { score: 4, label: 'Excellent' },
    generatePassphrase: 'orchid-lantern-tidal-moss-plume', generatePin: '482910', desktopStatus: { state: 'off' },
  }
  const ev = { addListener() {} }
  window.chrome = {
    runtime: { id: 'x', sendMessage: async (m) => ({ ok: true, value: R[m.op] }), onMessage: ev, getURL: (p) => p },
    storage: { local: { get: async () => ({}), set: async () => {} }, session: { get: async () => ({}), set: async () => {} } },
    tabs: { query: async () => [{ url: tab }], create: async () => {} },
  }
}
const browser = await chromium.launch()
async function popup(name, act) {
  const pg = await browser.newPage({ viewport: { width: 360, height: 560 }, deviceScaleFactor: 2 })
  await pg.addInitScript(stub, { rows, tab: 'https://github.com/login' })
  await pg.goto(`${base}/popup.html`)
  await pg.waitForSelector('.screen')
  if (act) await act(pg)
  await pg.waitForTimeout(400)
  return (await pg.screenshot()).toString('base64')
}
const shots = [
  ['01-popup-fill', 'Logins for this site, first', 'The popup lists the logins saved for the page you are on.', null],
  ['02-popup-item', 'Copy, reveal, one-time codes', 'Open an item to copy a password or a live one-time code.', async (pg) => { await pg.getByText('GitHub', { exact: true }).first().click() }],
  ['03-popup-generator', 'Generate strong passwords', 'Passwords, passphrases and PINs, made on your device.', async (pg) => { await pg.getByLabel('Generator').click() }],
]
for (const [file, head, sub, act] of shots) {
  const img = await popup(file, act)
  const pg = await browser.newPage({ viewport: { width: 1280, height: 800 } })
  await pg.setContent(`<body style="margin:0;width:1280px;height:800px;background:#fff8e1;font-family:Inter,system-ui,sans-serif;display:flex;align-items:center;justify-content:center;gap:80px">
    <div style="max-width:460px"><div style="font-size:15px;font-weight:600;color:#a06a00;letter-spacing:.06em">BEEBEEB PASS</div>
    <h1 style="font-size:44px;line-height:1.1;margin:12px 0;color:#1b1b1b">${head}</h1><p style="font-size:20px;color:#444;line-height:1.4">${sub}</p>
    <p style="font-size:14px;color:#666">End-to-end encrypted. Made in Europe.</p></div>
    <img src="data:image/png;base64,${img}" width="360" height="560" style="border-radius:12px;box-shadow:0 20px 60px rgba(0,0,0,.25)"></body>`)
  await pg.screenshot({ path: path.join(out, `${file}.png`) })
  await pg.close()
}
await browser.close(); srv.close()
