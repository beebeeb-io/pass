// pef-44 real check: does the unlocked session survive a killed background worker, and is it gone after lock, after until, after reload?
//   node proof.mjs --browser firefox|chrome --runs 3 --out file.json
// One fresh temp-profile browser per run: sign in on the popup page, then (1) kill the worker while unlocked -> popup unlocked,
// (2) lock, kill -> popup locked and no record, (3) unlock, move until into the past, kill -> locked and no record,
// (4) unlock, reload the extension -> locked. The kill is checked (Firefox backgroundState, Chrome service-worker target gone).
// Env: ACCT (json email/password/phrase), EXT_DIR, SELENIUM_MODULE, FIREFOX_BIN, GECKODRIVER, CHROME_BIN. Local stack only.
import { createRequire } from 'node:module'
import { readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
const arg = (n, d) => { const i = process.argv.indexOf(n); return i < 0 ? d : process.argv[i + 1] }
const browser = arg('--browser', 'firefox'), runs = Number(arg('--runs', '3')), out = arg('--out')
const acct = JSON.parse(readFileSync(process.env.ACCT, 'utf8'))
const req = createRequire(join(resolve(process.env.SELENIUM_MODULE), '..', 'x.js'))
const { Builder, By, until } = req('selenium-webdriver')
const firefox = req('selenium-webdriver/firefox'), chrome = req('selenium-webdriver/chrome')
const FF_ID = 'pass@beebeeb.io', FF_UUID = '6f1a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b', CHROME_ID = 'jakpgmdokgefemkokciimljinncamiej'
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const EXT = resolve(process.env.EXT_DIR)
const results = []
const rec = (run, name, ok, detail) => { results.push({ run, case: name, ok, detail }); console.log(JSON.stringify({ run, case: name, ok, detail })) }

async function launch() {
  if (browser === 'firefox') {
    const o = new firefox.Options(); o.setBinary(process.env.FIREFOX_BIN); o.addArguments('-headless')
    o.setPreference('extensions.webextensions.uuids', JSON.stringify({ [FF_ID]: FF_UUID }))
    const svc = new firefox.ServiceBuilder(process.env.GECKODRIVER).addArguments('--allow-system-access')
    const d = await new Builder().forBrowser('firefox').setFirefoxOptions(o).setFirefoxService(svc).build()
    await d.installAddon(EXT, true)
    return { d, ext: 'moz-extension://' + FF_UUID }
  }
  const o = new chrome.Options(); o.setChromeBinaryPath(process.env.CHROME_BIN)
  o.addArguments('--load-extension=' + EXT, '--disable-extensions-except=' + EXT, '--no-first-run', '--no-default-browser-check', '--no-sandbox', '--headless=new', '--window-size=1280,900')
  const d = await new Builder().forBrowser('chrome').setChromeOptions(o).build()
  return { d, ext: 'chrome-extension://' + CHROME_ID, dbg: (await d.getCapabilities()).get('goog:chromeOptions').debuggerAddress }
}
const { d, ext, dbg } = await launch()
let first = (await d.getAllWindowHandles())[0]
async function openTab(url) {
  const before = await d.getAllWindowHandles()
  if (before.length) await d.switchTo().window(before[0]).catch(() => {})
  if (browser !== 'firefox') { await d.switchTo().newWindow('tab'); await d.get(url); return }
  await d.setContext(firefox.Context.CHROME)
  await d.executeScript('const t = gBrowser.addTab(arguments[0], { triggeringPrincipal: Services.scriptSecurityManager.getSystemPrincipal() }); gBrowser.selectedTab = t;', url)
  await d.setContext(firefox.Context.CONTENT)
  for (let i = 0; i < 200; i++) { const f = (await d.getAllWindowHandles()).find((h) => !before.includes(h)); if (f) { await d.switchTo().window(f); return } await sleep(50) }
  throw new Error('no tab')
}
const closeTab = async () => { try { await d.close() } catch {} ; first = (await d.getAllWindowHandles())[0]; await d.switchTo().window(first) }
const ask = (op, args = []) => d.executeAsyncScript('const done = arguments[arguments.length - 1]; const t = setTimeout(() => done({ ok: false, error: "no answer in 30 s" }), 30000); chrome.runtime.sendMessage({ t: "popup", op: arguments[0], args: arguments[1] }, (r) => { clearTimeout(t); done(r ?? { ok: false, error: String(chrome.runtime.lastError && chrome.runtime.lastError.message) }) })', op, args)
const keys = (area) => d.executeAsyncScript('const done = arguments[arguments.length - 1]; chrome.storage[arguments[0]].get(null).then((o) => done(Object.keys(o).filter((k) => k.startsWith("resume:"))))', area)
const setRaw = (area, key, fn) => d.executeAsyncScript('const done = arguments[arguments.length - 1]; const [a, k] = arguments; chrome.storage[a].get(k).then((o) => { const v = o[k]; if (v) v.until = Date.now() - 1000; return v ? chrome.storage[a].set({ [k]: v }) : 0 }).then(() => done(true))', area, key)

async function alive() {
  if (browser === 'firefox') {
    await d.setContext(firefox.Context.CHROME)
    try { return await d.executeScript('const p = WebExtensionPolicy.getByID(arguments[0]); return p && p.extension ? String(p.extension.backgroundState) : "no-extension"', FF_ID) } finally { await d.setContext(firefox.Context.CONTENT) }
  }
  const list = await (await fetch('http://' + dbg + '/json/list')).json()
  return list.some((t) => t.type === 'service_worker' && t.url.includes(CHROME_ID)) ? 'running' : 'stopped'
}
async function kill(attempt = 0) {
  if (browser === 'firefox') {
    await d.setContext(firefox.Context.CHROME)
    try { await d.executeAsyncScript('const done = arguments[arguments.length - 1]; WebExtensionPolicy.getByID(arguments[0]).extension.terminateBackground().then(() => done(true), (e) => done(String(e)))', FF_ID) } finally { await d.setContext(firefox.Context.CONTENT) }
  } else {
    await d.sendDevToolsCommand('ServiceWorker.enable', {}).catch(() => {})
    await d.sendAndGetDevToolsCommand('ServiceWorker.stopAllWorkers', {}).catch((e) => console.log('stopAllWorkers:', String(e).slice(0, 80)))
  }
  let a
  for (let i = 0; i < 40; i++) { a = await alive(); if (a === 'stopped') return true; await sleep(250) }
  console.log('kill: background still ' + a)
  return attempt < 2 ? kill(attempt + 1) : false
}
const popupState = async () => { await openTab(ext + '/popup.html'); try { await sleep(1500); const s = (await ask('state')).value; const txt = (await d.findElement(By.css('body')).getText()).slice(0, 50).replace(/\n/g, ' / '); return { s, txt } } finally { await closeTab() } }
async function unlockedPopup() { // open, ask, return state; leaves nothing open
  return popupState()
}
async function waitRecord(want) { // poll the memory record
  await openTab(ext + '/popup.html')
  try { for (let i = 0; i < 40; i++) { await ask('vaults'); const k = await keys('session'); if (k.includes('resume:mem') === want) return k; await sleep(500) } return await keys('session') } finally { await closeTab() }
}

try {
  await sleep(2000)
  await openTab(ext + '/popup.html')
  await (await d.wait(until.elementLocated(By.css('input[type=email]')), 30000)).sendKeys(acct.email)
  await d.findElement(By.css('input[type=password]')).sendKeys(acct.password)
  await d.findElement(By.css('button.primary')).click()
  let st
  for (let i = 0; i < 240; i++) {
    st = (await ask('state')).value
    if (st === 'unlocked') break
    const ta = await d.findElements(By.css('textarea'))
    if (ta.length && !(await ta[0].getAttribute('value'))) { await ta[0].sendKeys(acct.phrase); await d.findElement(By.css('button.primary')).click() }
    await sleep(500)
  }
  if (st !== 'unlocked') throw new Error('sign-in did not unlock: ' + (await d.findElement(By.css('body')).getText()).slice(0, 300))
  console.log('autoLockMinutes', JSON.stringify(await ask('autoLockMinutes')))
  await closeTab()
  const unlock1 = async () => { await openTab(ext + '/popup.html'); try { await ask('unlock', [acct.password]); return (await ask('state')).value } finally { await closeTab() } }
  const unlock = async () => { for (let i = 0; ; i++) { try { return await unlock1() } catch (e) { if (i >= 8) { console.log('unlock failing; url', await d.getCurrentUrl().catch(() => '?'), 'handles', (await d.getAllWindowHandles()).length, 'worker', await alive().catch(() => '?')); throw e } await sleep(1500) } } } // right after a reload the extension may not be up yet
  for (let run = 1; run <= runs; run++) {
    // 1. kill while unlocked
    let k = await waitRecord(true)
    const dead = await kill(); let p = await popupState()
    rec(run, 'kill-unlocked', dead && p.s === 'unlocked', { recordBefore: k, workerDied: dead, ...p })
    // 2. lock, then kill
    await waitRecord(true)
    await openTab(ext + '/popup.html'); await ask('lock'); const afterLock = await keys('session'); await closeTab()
    const dead2 = await kill(); p = await popupState()
    rec(run, 'after-lock', dead2 && p.s === 'locked' && !afterLock.includes('resume:mem'), { recordAfterLock: afterLock, workerDied: dead2, ...p })
    // 3. unlock, until passes, kill
    const u1 = await unlock(); await waitRecord(true)
    await openTab(ext + '/popup.html'); await setRaw('session', 'resume:mem'); await setRaw('local', 'resume:disk'); await closeTab()
    const dead3 = await kill(); p = await popupState()
    await openTab(ext + '/popup.html'); const left = await keys('session'); await closeTab()
    rec(run, 'after-until', u1 === 'unlocked' && dead3 && p.s === 'locked' && !left.includes('resume:mem'), { unlockedBefore: u1, recordLeft: left, workerDied: dead3, ...p })
    // 4. unlock, reload the extension
    const u2 = await unlock(); await waitRecord(true)
    await openTab(ext + '/popup.html'); await d.executeScript('setTimeout(() => chrome.runtime.reload(), 50)').catch(() => {}); await sleep(3000)
    await d.switchTo().window((await d.getAllWindowHandles())[0]).catch(() => {})
    await sleep(2000)
    let tries = 0; for (; tries < 10; tries++) { try { p = await popupState(); break } catch { await sleep(1000) } }
    rec(run, 'after-reload', u2 === 'unlocked' && p.s === 'locked', { unlockedBefore: u2, ...p })
    await unlock()
  }
} catch (e) { console.error(String(e && e.stack || e)); results.push({ error: String(e && e.stack || e) }) }
finally { await d.quit().catch(() => {}) }
const okN = results.filter((r) => r.ok).length, tot = results.filter((r) => 'ok' in r).length
console.log('RESULT ' + browser + ' ' + okN + '/' + tot)
if (out) writeFileSync(out, JSON.stringify({ browser, results }, null, 1))
process.exit(0)
