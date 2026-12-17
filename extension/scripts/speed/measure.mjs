// Speed measurement (Selenium): the in-page card (an iframe in the host shadow root) and the picked login, in Firefox or Chrome, against the local stack through the delay proxy.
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
import { assertLocalBuild } from '../guard.mjs'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const arg = (n, d) => { const i = process.argv.indexOf(n); return i < 0 ? d : process.argv[i + 1] }
const browser = arg('--browser', 'firefox')
try { assertLocalBuild(resolve(here, browser === 'firefox' ? '../../dist-firefox' : '../../dist')) } catch (e) { console.error(e.message); process.exit(1) } // aborts before any browser starts
const runs = Number(arg('--runs', '10'))
const label = arg('--label', 'run')
const also = (arg('--also', '') || '').split(',').filter(Boolean)
const out = arg('--out')
const idleSecs = Number(arg('--idle', '0')) // --idle S --idle-runs N: N more cards, each after S seconds without any request (a stopped service worker wakes for it)
const idleRuns = Number(arg('--idle-runs', '0'))
const gapMs = Number(arg('--gap', '0')) // pause between the popup (and vault tab) opens: a person does not reopen it within the worker's last answer
const series = Number(arg('--series', '0')) // --series N --series-idle S: N series of --runs popups; each starts after S seconds without any request; the first popup of a series is the cold one
const seriesFill = process.argv.includes('--series-fill')
const seriesIdle = Number(arg('--series-idle', '8'))
const healthWaitMs = Number(arg('--health-wait', '0')) // wait this long after each popup for its Health badge (it comes after a quiet moment in the worker: 25000 for a real read)
const autolock = Number(arg('--autolock', '0')) // minutes: set the auto-lock after sign-in (the default 1 minute locks a long vault loop; 0 = leave it)
const shot = arg('--shot') // PNG of the open card (once)
let shotDone = false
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
const proxyLog = async () => (await (await fetch(COUNTER)).json()).log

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
    // --allow-system-access: Firefox refuses navigation to moz-extension:// from WebDriver, so the extension pages are opened from the chrome context
    const svc = new firefox.ServiceBuilder(process.env.GECKODRIVER ?? join(homedir(), '.cache/selenium/geckodriver/mac-arm64/0.37.1/geckodriver')).addArguments('--allow-system-access')
    const d = await new Builder().forBrowser('firefox').setFirefoxOptions(o).setFirefoxService(svc).build()
    await d.installAddon(resolve(here, '../../dist-firefox'), true)
    return { d, ext: `moz-extension://${FF_UUID}` }
  }
  const o = new chrome.Options()
  o.setChromeBinaryPath(process.env.CHROME_BIN ?? join(homedir(), '.cache/puppeteer/chrome/mac_arm-131.0.6778.204/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing'))
  o.addArguments(...(process.env.CHROME_ARGS ?? '').split(' ').filter(Boolean)) // e.g. --no-sandbox --disable-features=DisableLoadExtensionCommandLineSwitch (distro Chromium)
  o.addArguments(`--load-extension=${resolve(here, '../../dist')}`, '--no-first-run', '--no-default-browser-check', '--window-size=1280,900')
  if (!process.env.HEADED) o.addArguments('--headless=new')
  const d = await new Builder().forBrowser('chrome').setChromeOptions(o).build()
  return { d, ext: `chrome-extension://${CHROME_ID}` }
}

/** Opens an extension page in a new tab and switches to it. */
async function openTab(d, url) {
  if (browser !== 'firefox') { await d.switchTo().newWindow('tab'); await d.get(url); return }
  const before = await d.getAllWindowHandles()
  await d.setContext(firefox.Context.CHROME)
  await d.executeScript('const t = gBrowser.addTab(arguments[0], { triggeringPrincipal: Services.scriptSecurityManager.getSystemPrincipal() }); gBrowser.selectedTab = t;', url)
  await d.setContext(firefox.Context.CONTENT)
  for (let i = 0; i < 100; i++) {
    const now = await d.getAllWindowHandles()
    const fresh = now.find((h) => !before.includes(h))
    if (fresh) { await d.switchTo().window(fresh); return }
    await sleep(50)
  }
  throw new Error('the extension page did not open')
}

async function signIn(d, ext) {
  const first = (await d.getAllWindowHandles())[0]
  await sleep(2000) // the extension's worker is up
  await openTab(d, `${ext}/popup.html`)
  const email = await d.wait(until.elementLocated(By.css('input[type=email]')), 20000)
  await email.sendKeys(seed.email)
  await d.findElement(By.css('input[type=password]')).sendKeys(seed.password)
  await d.findElement(By.css('button.lk-go, button.primary')).click()
  const LIST = '.vl-r' // a list row: the redesigned rows are .row.vl-r (a button, or a div for the suggested login), no longer always button.row
  const next = await d.wait(until.elementLocated(By.css(`textarea, ${LIST}, .error:not([hidden])`)), 60000).catch(async () => { throw new Error(`sign-in: no list, phrase box or error; the page says: ${(await d.findElement(By.css('body')).getText()).replace(/\s+/g, ' ').slice(0, 600)}`) })
  if ((await next.getTagName()) === 'textarea') {
    await next.sendKeys(seed.phrase)
    await d.findElement(By.css('button.lk-go, button.primary')).click()
  }
  try { await d.wait(until.elementLocated(By.css(LIST)), 120000) } catch (e) {
    throw new Error(`sign-in did not reach the list; the page says: ${(await d.findElement(By.css('body')).getText()).slice(0, 900)}`)
  }
  await d.close(); await d.switchTo().window(first)
}

const HOST = `return [...document.documentElement.children].find((e) => e.hasAttribute('popover') && e.dataset.shownMs !== undefined) || null`
async function pollHost(d, attr, ms = Number(process.env.POLL_MS ?? 40000)) {
  const t = Date.now()
  let seen = ''
  while (Date.now() - t < ms) {
    if (attr === 'filledMs') seen = (await d.executeScript(`const h = (function(){ ${HOST} })(); return h ? (h.dataset.fillError ? 'fillError ' + h.dataset.fillError : (h.shadowRoot && h.shadowRoot.querySelector('iframe') ? 'frame open' : 'frame closed')) : 'no host'`)) || seen
    const v = await d.executeScript(`const h = (function(){ ${HOST} })(); return h ? (h.dataset.${attr} ?? null) : null`)
    if (v !== null) return Number(v)
    await sleep(15)
  }
  const dump = await d.executeScript(`return [...document.documentElement.children].map((e) => e.tagName + (e.shadowRoot ? ' shadow: ' + (e.shadowRoot.querySelector('iframe') ? 'iframe' : 'no iframe') : '') + ' ' + JSON.stringify(e.dataset)).join(' | ')`)
  if (globalThis.__probe) console.log('worker probe:', await globalThis.__probe().catch((e) => String(e)))
  throw new Error(`no ${attr} within ${ms} ms; the card said last: ${seen}; the page has: ${dump}`)
}

async function oneRun(d) {
  await d.get(`http://localhost:${PAGE}/`)
  await sleep(700) // the content script is in
  const user = await d.findElement(By.css('input[name=user]'))
  await d.actions().move({ origin: user }).click().perform()
  const shown = await pollHost(d, 'shownMs')
  await sleep(700) // the card ignores clicks for its first 500 ms
  if (shot && !shotDone) { shotDone = true; writeFileSync(shot, await d.takeScreenshot(), 'base64') }
  // The redesigned card is an extension-origin iframe inside the host's (open, in BB_E2E builds) shadow root; its rows are buttons with a .tile.
  const host = await d.executeScript(`return (function(){ ${HOST} })()`)
  const root = await host.getShadowRoot()
  const iframe = await root.findElement(By.css('iframe'))
  await d.switchTo().frame(iframe)
  try {
    const tile = await d.wait(until.elementLocated(By.css('button .tile')), 5000)
    await d.actions().move({ origin: tile }).click().perform()
  } finally { await d.switchTo().defaultContent() }
  const filled = await pollHost(d, 'filledMs')
  const at = await d.executeScript(`const h = (function(){ ${HOST} })(); return [Number(h.dataset.clickedAt), Number(h.dataset.filledAt)]`)
  const inside = (await proxyLog()).filter((x) => x.t >= at[0] && x.t <= at[1]).map((x) => x.req)
  if (inside.length) console.log(`    request between click and fill: ${inside.join(', ')}`)
  const value = await d.executeScript(`return document.querySelector('input[name=user]').value`)
  if (!value) throw new Error('the field is empty after the fill')
  return { shown, filled, requests: inside.length }
}

async function readyOf(d, url, attr) {
  const t = await d.getAllWindowHandles()
  await openTab(d, url)
  try {
    if (process.env.DEBUG_CACHE) console.log('    cache:', await d.executeAsyncScript(`const done = arguments[arguments.length - 1]; chrome.storage.session.get(null).then((o) => done(Object.keys(o).map((k) => k + ':' + JSON.stringify(o[k]).length).join(' ')))`))
    const t0 = Date.now()
    while (Date.now() - t0 < 20000) {
      const v = await d.executeScript(`return document.body && document.body.dataset.${attr} || null`)
      if (v !== null) {
        if (process.env.DEBUG_CACHE) { console.log('    dbg:', await d.executeScript('return document.body.dataset.dbg')) }
        if (attr === 'readyMs') { // the stages, and (up to 6 s later) the health badge of 47
          for (let i = 0; i < healthWaitMs / 25; i++) { const hm = await d.executeScript('return document.body.dataset.healthMs || null'); if (hm !== null) { res.health.push(Number(hm)); break } await sleep(25) }
          res.stages.push(await d.executeScript('return document.body.dataset.stages || ""'))
        }
        return Number(v)
      }
      await sleep(25)
    }
    console.log(`    ${url.split('/').pop()}: no ${attr} within 20 s; the page says: ${((await d.executeScript('return document.body ? document.body.innerText : ""')) || '').slice(0, 300).replace(/\s+/g, ' ')} | error detail: ${await d.executeScript('const e = document.querySelector(".detail-err"); return e ? e.textContent : ""')}`)
    return undefined // the build sets no such attribute
  } finally { await d.close(); await d.switchTo().window(t[0]) }
}

const { d, ext } = await launch()
globalThis.__probe = async () => { // when a card never fills: does the worker answer at all?
  const keep = await d.getWindowHandle()
  await openTab(d, `${ext}/popup.html`)
  try {
    return await d.executeAsyncScript(`const done = arguments[arguments.length - 1]; const t = setTimeout(() => done('no answer in 8 s'), 8000); chrome.runtime.sendMessage({ t: 'popup', op: 'state', args: [] }, (r) => { clearTimeout(t); done(JSON.stringify(r)) })`)
  } finally { await d.close(); await d.switchTo().window(keep) }
}
const res = { label, browser, runs, shown: [], filled: [], requests: [], popup: [], popupFirst: [], popupWorst: [], popupSeries: [], health: [], stages: [], vault: [], afterIdle: [], failed: 0 }
try {
  await signIn(d, ext)
  if (autolock) { // the worker's own setting, through the op the popup's settings use
    await openTab(d, `${ext}/popup.html`)
    console.log('    auto-lock set:', await d.executeAsyncScript(`const done = arguments[arguments.length - 1]; chrome.runtime.sendMessage({ t: 'popup', op: 'setAutoLockMinutes', args: [${autolock}] }, (r) => done(JSON.stringify(r)))`))
    const hs = await d.getAllWindowHandles(); await d.close(); await d.switchTo().window(hs[0])
  }
  await sleep(500) // the popup's health report (started on open) waits for 20 s without a card or fill request, and these runs keep the worker busy
  await oneRun(d).catch(() => {}) // warm-up: the first card after unlock may start the live socket
  await sleep(500)
  for (let i = 0; i < runs; i++) {
    const r = await oneRun(d).catch((e) => { res.failed++; console.log(`  run ${i + 1}: FAILED ${String(e.message).slice(0, 160)}`); return undefined })
    if (!r) continue
    res.shown.push(r.shown); res.filled.push(r.filled); res.requests.push(r.requests)
    await sleep(5000) // the fill's bookkeeping (use count, change events; it starts after 1.5 s without a request) is done before the next run
    console.log(`  run ${i + 1}: card ${r.shown.toFixed(0)} ms, fill ${r.filled.toFixed(0)} ms, requests ${r.requests}`)
  }
  for (let i = 0; i < idleRuns; i++) {
    await sleep(idleSecs * 1000)
    const r = await oneRun(d)
    res.afterIdle.push(r.shown)
    console.log(`  after ${idleSecs} s idle: card ${r.shown.toFixed(0)} ms, fill ${r.filled.toFixed(0)} ms`)
  }
  if (also.includes('ops')) { // the worker's own cost of the popup's calls, timed from an extension page
    await openTab(d, `${ext}/popup.html`)
    for (let i = 0; i < 3; i++) console.log('    ops:', await d.executeAsyncScript(`const done = arguments[arguments.length - 1]; const ask = (op, args) => new Promise((r) => chrome.runtime.sendMessage({ t: 'popup', op, args }, r)); (async () => { const out = []; let t = performance.now(); const v = await ask('vaults', []); out.push('vaults ' + Math.round(performance.now() - t)); const id = (v.value ?? v.v ?? v)[0].id; t = performance.now(); const it = await ask('items', [id]); out.push('items ' + Math.round(performance.now() - t) + ' (' + JSON.stringify(it).length + ' bytes)'); t = performance.now(); await ask('lastUsed', [id]); out.push('lastUsed ' + Math.round(performance.now() - t)); done(out.join(', ')) })()`))
    await d.close(); await d.switchTo().window((await d.getAllWindowHandles())[0])
  }
  if (also.includes('popup') && series) for (let s = 0; s < series; s++) { // series: quiet S seconds, then `runs` popups `gap` ms apart
    if (seriesFill) { await oneRun(d).catch((e) => console.log('    fill run failed: ' + String(e.message).slice(0, 120))) } // a card + fill, like a person's day: its use count drops the worker's read cache
    await sleep(seriesIdle * 1000)
    const one = []
    for (let i = 0; i < runs; i++) { const v = await readyOf(d, `${ext}/popup.html`, 'readyMs'); if (v !== undefined) one.push(v); await sleep(gapMs) }
    res.popupSeries.push(one); if (one.length) { res.popupFirst.push(one[0]); res.popupWorst.push(Math.max(...one)) }
    console.log(`  series ${s + 1}: first ${one[0]} ms, then ${one.slice(1).join(' ')} | stages of the first: ${res.stages[res.stages.length - runs] ?? ''}`)
  }
  else if (also.includes('popup')) for (let i = 0; i < runs; i++) { const v = await readyOf(d, `${ext}/popup.html`, 'readyMs'); if (v !== undefined) res.popup.push(v); await sleep(gapMs) }
  if (also.includes('vault')) { // the first visit shows the "This browser is linked" intro: open the vault from it once, so the measured visits land on the list
    await openTab(d, `${ext}/vault.html`)
    const go = await d.wait(until.elementLocated(By.xpath("//*[self::button or self::a][contains(., 'Open my vault')]")), 10000).catch(() => undefined)
    if (go) await go.click()
    await sleep(9000) // the first list of 1243 items takes about 4 s; the intro stays until it has loaded
    const h0 = await d.getAllWindowHandles(); await d.close(); await d.switchTo().window(h0.find((h) => h !== h0[h0.length - 1]) ?? h0[0])
  }
  if (also.includes('vault')) for (let i = 0; i < runs; i++) { const v = await readyOf(d, `${ext}/vault.html`, 'listReadyMs'); if (v !== undefined) res.vault.push(v); await sleep(gapMs) }
} finally { await d.quit().catch(() => {}); site.close() }

const sum2 = (a) => a.length ? { median: median(a), p90: p90(a), n: a.length } : null
const sum = (k) => res[k].length ? { median: median(res[k]), p90: p90(res[k]), n: res[k].length } : null
res.summary = { card_ms: sum('shown'), fill_ms: sum('filled'), popup_ready_ms: sum('popup'), popup_first_ms: sum('popupFirst'), popup_worst_of_series_ms: sum('popupWorst'), popup_rest_ms: res.popupSeries.length ? sum2(res.popupSeries.flatMap((s) => s.slice(1))) : null, health_ms: sum('health'), vault_list_ready_ms: sum('vault'), failed_runs: res.failed, fill_requests_max: Math.max(0, ...res.requests) }
console.log(`${label} ${browser}: card median ${res.summary.card_ms?.median} p90 ${res.summary.card_ms?.p90} | fill median ${res.summary.fill_ms?.median} p90 ${res.summary.fill_ms?.p90} | requests between click and fill: max ${res.summary.fill_requests_max}`)
if (res.summary.popup_ready_ms) console.log(`  popup ready median ${res.summary.popup_ready_ms.median} p90 ${res.summary.popup_ready_ms.p90}`)
if (res.summary.popup_first_ms) console.log(`  popup FIRST of a series: median ${res.summary.popup_first_ms.median} p90 ${res.summary.popup_first_ms.p90} (n ${res.summary.popup_first_ms.n}); slowest of each series median ${res.summary.popup_worst_of_series_ms?.median} p90 ${res.summary.popup_worst_of_series_ms?.p90}; the rest median ${res.summary.popup_rest_ms?.median}`)
if (res.summary.health_ms) console.log(`  popup health badge median ${res.summary.health_ms.median} p90 ${res.summary.health_ms.p90} (n ${res.summary.health_ms.n})`)
if (res.summary.vault_list_ready_ms) console.log(`  vault list ready median ${res.summary.vault_list_ready_ms.median} p90 ${res.summary.vault_list_ready_ms.p90}`)
if (out) writeFileSync(out, JSON.stringify(res, null, 2))
process.exit(0)
