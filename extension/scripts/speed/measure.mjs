// Speed measurement (Selenium): the in-page card and the picked login, in Firefox or Chrome, against the local stack through the delay proxy.
//   node extension/scripts/speed/measure.mjs --browser firefox|chrome --runs 10 [--label before] [--out file.json] [--also popup,vault]
// Needs: dev builds with BB_E2E=1 (they set data attributes) against the proxy (BB_E2E=1 BB_API_URL=http://localhost:3101/api bun run build
// and build:firefox), delay-proxy.ts running, the seed (seed-big.ts) done. Reads: the in-page host's data-shown-ms (pointer event -> card
// painted with its rows) and data-filled-ms (click on the row -> value in the field), body.dataset.readyMs (popup) and
// body.dataset.listReadyMs (vault tab) when the build sets them. Counts HTTP requests at the proxy between the row click and the filled value.
// Env: SELENIUM_MODULE (dir of selenium-webdriver, default: resolved from here), FIREFOX_BIN, CHROME_BIN (Chrome for Testing; branded Chrome
// ignores --load-extension), GECKODRIVER, SEED (default ~/.local/state/pass-local/seed-big.json), HEADED=1. Temp profiles only.
import http from 'node:http'
import { createRequire } from 'node:module'
import { readFileSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const arg = (n, d) => { const i = process.argv.indexOf(n); return i < 0 ? d : process.argv[i + 1] }
const browser = arg('--browser', 'firefox')
const runs = Number(arg('--runs', '10'))
const label = arg('--label', 'run')
const also = (arg('--also', '') || '').split(',').filter(Boolean)
const out = arg('--out')
const seed = JSON.parse(readFileSync(process.env.SEED ?? join(homedir(), '.local/state/pass-local/seed-big.json'), 'utf8'))
const req = createRequire(process.env.SELENIUM_MODULE ? join(resolve(process.env.SELENIUM_MODULE), '..', 'x.js') : import.meta.url)
const { Builder, By, until } = req('selenium-webdriver')
const firefox = req('selenium-webdriver/firefox')
const chrome = req('selenium-webdriver/chrome')

const FF_UUID = '6f1a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b'
const CHROME_ID = 'jakpgmdokgefemkokciimljinncamiej'
const PAGE = 8123
const COUNTER = process.env.COUNTER ?? 'http://127.0.0.1:3102/count'
const median = (a) => { const s = [...a].sort((x, y) => x - y); const m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2 }
const p90 = (a) => [...a].sort((x, y) => x - y)[Math.max(0, Math.ceil(a.length * 0.9) - 1)]
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const count = async () => (await (await fetch(COUNTER)).json()).requests

// The page the card opens on: a plain login form on http://localhost:8123 (the seed saved three logins for it).
const site = http.createServer((_, res) => {
  res.setHeader('content-type', 'text/html')
  res.end('<!doctype html><meta charset=utf-8><title>Measure</title><form onsubmit="return false"><p><input name="user" autocomplete="username" style="width:260px"></p><p><input name="pw" type="password" autocomplete="current-password" style="width:260px"></p></form>')
}).listen(PAGE, '127.0.0.1')

async function launch() {
  if (browser === 'firefox') {
    const o = new firefox.Options()
    o.setBinary(process.env.FIREFOX_BIN ?? '/Applications/Firefox.app/Contents/MacOS/firefox')
    if (!process.env.HEADED) o.addArguments('-headless')
    o.setPreference('extensions.webextensions.uuids', JSON.stringify({ 'pass@beebeeb.io': FF_UUID }))
    const svc = new firefox.ServiceBuilder(process.env.GECKODRIVER ?? join(homedir(), '.cache/selenium/geckodriver/mac-arm64/0.37.1/geckodriver'))
    const d = await new Builder().forBrowser('firefox').setFirefoxOptions(o).setFirefoxService(svc).build()
    await d.installAddon(resolve(here, '../../dist-firefox'), true)
    return { d, ext: `moz-extension://${FF_UUID}` }
  }
  const o = new chrome.Options()
  o.setChromeBinaryPath(process.env.CHROME_BIN ?? join(homedir(), '.cache/puppeteer/chrome/mac_arm-131.0.6778.204/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing'))
  o.addArguments(`--load-extension=${resolve(here, '../../dist')}`, '--no-first-run', '--no-default-browser-check', '--window-size=1280,900')
  if (!process.env.HEADED) o.addArguments('--headless=new')
  const d = await new Builder().forBrowser('chrome').setChromeOptions(o).build()
  return { d, ext: `chrome-extension://${CHROME_ID}` }
}

async function signIn(d, ext) {
  await d.get(`${ext}/popup.html`)
  const email = await d.wait(until.elementLocated(By.css('input[type=email]')), 20000)
  await email.sendKeys(seed.email)
  await d.findElement(By.css('input[type=password]')).sendKeys(seed.password)
  await d.findElement(By.css('button.primary')).click()
  const phrase = await d.wait(until.elementLocated(By.css('textarea')), 60000)
  await phrase.sendKeys(seed.phrase)
  await d.findElement(By.css('button.primary')).click()
  await d.wait(until.elementLocated(By.css('button.row')), 120000)
}

const HOST = `return [...document.documentElement.children].find((e) => e.hasAttribute('popover') && e.dataset.shownMs !== undefined) || null`
async function pollHost(d, attr, ms = 15000) {
  const t = Date.now()
  while (Date.now() - t < ms) {
    const v = await d.executeScript(`const h = (function(){ ${HOST} })(); return h ? (h.dataset.${attr} ?? null) : null`)
    if (v !== null) return Number(v)
    await sleep(15)
  }
  throw new Error(`no ${attr} within ${ms} ms`)
}

async function oneRun(d) {
  await d.get(`http://localhost:${PAGE}/`)
  await sleep(700) // the content script is in
  const user = await d.findElement(By.css('input[name=user]'))
  await d.actions().move({ origin: user }).click().perform()
  const shown = await pollHost(d, 'shownMs')
  await sleep(700) // the card ignores clicks for its first 500 ms
  const host = await d.executeScript(`return (function(){ ${HOST} })()`)
  const root = await host.getShadowRoot()
  const tile = await root.findElement(By.css('.tile'))
  const n0 = await count()
  await d.actions().move({ origin: tile }).click().perform()
  const filled = await pollHost(d, 'filledMs')
  const n1 = await count()
  const value = await d.executeScript(`return document.querySelector('input[name=user]').value`)
  if (!value) throw new Error('the field is empty after the fill')
  return { shown, filled, requests: n1 - n0 }
}

async function readyOf(d, url, attr) {
  const t = await d.getAllWindowHandles()
  await d.switchTo().newWindow('tab')
  try {
    await d.get(url)
    const t0 = Date.now()
    while (Date.now() - t0 < 20000) {
      const v = await d.executeScript(`return document.body && document.body.dataset.${attr} || null`)
      if (v !== null) return Number(v)
      await sleep(25)
    }
    return undefined // the build sets no such attribute (task 02 adds them)
  } finally { await d.close(); await d.switchTo().window(t[0]) }
}

const { d, ext } = await launch()
const res = { label, browser, runs, shown: [], filled: [], requests: [], popup: [], vault: [] }
try {
  await signIn(d, ext)
  await sleep(3000)
  await oneRun(d).catch(() => {}) // warm-up: the first card after unlock may start the live socket
  await sleep(1500)
  for (let i = 0; i < runs; i++) {
    const r = await oneRun(d)
    res.shown.push(r.shown); res.filled.push(r.filled); res.requests.push(r.requests)
    console.log(`  run ${i + 1}: card ${r.shown.toFixed(0)} ms, fill ${r.filled.toFixed(0)} ms, requests ${r.requests}`)
  }
  if (also.includes('popup')) for (let i = 0; i < runs; i++) { const v = await readyOf(d, `${ext}/popup.html`, 'readyMs'); if (v !== undefined) res.popup.push(v) }
  if (also.includes('vault')) for (let i = 0; i < runs; i++) { const v = await readyOf(d, `${ext}/vault.html`, 'listReadyMs'); if (v !== undefined) res.vault.push(v) }
} finally { await d.quit().catch(() => {}); site.close() }

const sum = (k) => res[k].length ? { median: median(res[k]), p90: p90(res[k]), n: res[k].length } : null
res.summary = { card_ms: sum('shown'), fill_ms: sum('filled'), popup_ready_ms: sum('popup'), vault_list_ready_ms: sum('vault'), fill_requests_max: Math.max(0, ...res.requests) }
console.log(`${label} ${browser}: card median ${res.summary.card_ms?.median} p90 ${res.summary.card_ms?.p90} | fill median ${res.summary.fill_ms?.median} p90 ${res.summary.fill_ms?.p90} | requests between click and fill: max ${res.summary.fill_requests_max}`)
if (res.summary.popup_ready_ms) console.log(`  popup ready median ${res.summary.popup_ready_ms.median} p90 ${res.summary.popup_ready_ms.p90}`)
if (res.summary.vault_list_ready_ms) console.log(`  vault list ready median ${res.summary.vault_list_ready_ms.median} p90 ${res.summary.vault_list_ready_ms.p90}`)
if (out) writeFileSync(out, JSON.stringify(res, null, 2))
process.exit(0)
