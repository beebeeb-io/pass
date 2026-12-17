// Firefox capture of the extension (the target engine): headless Firefox + geckodriver (Selenium), the unpacked Firefox build,
// a fresh temp profile per theme and scale, signed in as the seed account A. Local stack only.
//   node fidelity/ext/firefox.mjs --out DIR [--scales 1,2] [--themes light,dark]
// Env: ACCT (json email/password/phrase), EXT_DIR (extension/dist from build:firefox), SELENIUM_MODULE, FIREFOX_BIN, GECKODRIVER.
// Output: DIR/ff-<state>-<theme>[@2x].png and DIR/ff-manifest.json (state, theme, scale, ok, note).
import { createRequire } from 'node:module'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { assertLocalBuild } from '../../../extension/scripts/guard.mjs'
const arg = (n, d) => { const i = process.argv.indexOf(n); return i < 0 ? d : process.argv[i + 1] }
const OUT = resolve(arg('--out', 'out/ext-firefox')); mkdirSync(OUT, { recursive: true })
const scales = arg('--scales', '1,2').split(',').map(Number), themes = arg('--themes', 'light,dark').split(',')
const acct = JSON.parse(readFileSync(process.env.ACCT, 'utf8'))
const req = createRequire(join(resolve(process.env.SELENIUM_MODULE), '..', 'x.js'))
const { Builder, By, until } = req('selenium-webdriver')
const firefox = req('selenium-webdriver/firefox')
const FF_ID = 'pass@beebeeb.io', FF_UUID = '6f1a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b'
const EXT = resolve(process.env.EXT_DIR)
assertLocalBuild(EXT) // aborts before any browser starts (dev builds never reach production)
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const results = []
let d, first
async function launch(theme, scale) {
  const o = new firefox.Options(); o.setBinary(process.env.FIREFOX_BIN); o.addArguments('-headless')
  o.setPreference('extensions.webextensions.uuids', JSON.stringify({ [FF_ID]: FF_UUID }))
  o.setPreference('layout.css.devPixelsPerPx', String(scale))
  o.setPreference('layout.css.prefers-color-scheme.content-override', theme === 'dark' ? 0 : 1)
  const svc = new firefox.ServiceBuilder(process.env.GECKODRIVER).addArguments('--allow-system-access')
  d = await new Builder().forBrowser('firefox').setFirefoxOptions(o).setFirefoxService(svc).build()
  await d.installAddon(EXT, true); first = (await d.getAllWindowHandles())[0]; await sleep(2000)
}
async function openTab(url) {
  const before = await d.getAllWindowHandles()
  await d.setContext(firefox.Context.CHROME)
  await d.executeScript('const t = gBrowser.addTab(arguments[0], { triggeringPrincipal: Services.scriptSecurityManager.getSystemPrincipal() }); gBrowser.selectedTab = t;', url)
  await d.setContext(firefox.Context.CONTENT)
  for (let i = 0; i < 200; i++) { const f = (await d.getAllWindowHandles()).find((h) => !before.includes(h)); if (f) { await d.switchTo().window(f); return } await sleep(50) }
  throw new Error('no tab')
}
const closeTab = async () => { try { await d.close() } catch {} ; first = (await d.getAllWindowHandles())[0]; await d.switchTo().window(first) }
const ask = (op, args = []) => d.executeAsyncScript('const done = arguments[arguments.length - 1]; const t = setTimeout(() => done({ ok: false, error: "no answer in 30 s" }), 30000); chrome.runtime.sendMessage({ t: "popup", op: arguments[0], args: arguments[1] }, (r) => { clearTimeout(t); done(r ?? { ok: false, error: String(chrome.runtime.lastError && chrome.runtime.lastError.message) }) })', op, args)
const size = (w, h) => d.manage().window().setRect({ width: w, height: h })
const css = (s) => d.findElement(By.css(s))
async function shot(id, theme, scale, note) {
  const file = 'ff-' + id + '-' + theme + (scale === 2 ? '@2x' : '') + '.png'
  writeFileSync(join(OUT, file), await d.takeScreenshot(), 'base64')
  results.push({ id, theme, scale, file, ok: true, note }); console.log('ok', file)
}
const fail = (id, theme, scale, e) => { results.push({ id, theme, scale, ok: false, note: String(e && e.message || e).slice(0, 200) }); console.log('FAIL', id, theme, scale, String(e && e.message || e).slice(0, 120)) }
const popup = async (w = 380, h = 600) => { await openTab('moz-extension://' + FF_UUID + '/popup.html'); await size(w, h); await sleep(1200) }
async function step(id, theme, scale, fn, note) { try { await fn(); await shot(id, theme, scale, note) } catch (e) { fail(id, theme, scale, e) } }
async function signedOutShots(theme, scale) {
  await step('popup-welcome', theme, scale, async () => { await popup(); await d.wait(until.elementLocated(By.css('body *')), 10000); await sleep(800) })
  await step('popup-signin', theme, scale, async () => {
    const b = await d.findElements(By.xpath("//button[contains(translate(., 'SIGN', 'sign'), 'sign in')]")); if (b.length) await b[0].click(); await sleep(600)
    await css('input[type=email]')
  })
}
async function signIn() {
  await (await d.wait(until.elementLocated(By.css('input[type=email]')), 30000)).sendKeys(acct.email)
  await css('input[type=password]').sendKeys(acct.password); await css('button.lk-go, button.primary').click()
  let st
  for (let i = 0; i < 240; i++) {
    st = (await ask('state')).value; if (st === 'unlocked') break
    const ta = await d.findElements(By.css('textarea'))
    if (ta.length && !(await ta[0].getAttribute('value'))) { await ta[0].sendKeys(acct.phrase); await css('button.lk-go, button.primary').click() }
    await sleep(500)
  }
  if (st !== 'unlocked') throw new Error('sign-in did not unlock')
}
try {
  for (const scale of scales) for (const theme of themes) {
    console.log('--- firefox', theme, scale + 'x'); await launch(theme, scale)
    try {
      await signedOutShots(theme, scale)
      await signIn()
      await d.executeAsyncScript('const done = arguments[arguments.length - 1]; chrome.storage.local.set({ extLinkedShown: "done" }).then(() => done(true))') // as the Chromium harness: no one-time linked card in front of the list
      await closeTab()
      await step('popup-list', theme, scale, async () => { await popup(); await d.wait(until.elementLocated(By.css('button.row')), 30000); await sleep(800) })
      await step('popup-item', theme, scale, async () => { await css('button.row').click(); await sleep(900) })
      await closeTab()
      await step('popup-menu', theme, scale, async () => { await popup(); await sleep(1500); const back = await d.findElements(By.css('button.back, button[aria-label=Back]')); if (back.length && !(await d.findElements(By.css('button.row'))).length) { await back[0].click(); await sleep(800) } await d.wait(until.elementLocated(By.css('button.row')), 30000); const b = await d.findElements(By.css('button[aria-haspopup=menu]')); await b[b.length - 1].click(); await sleep(600) })
      await closeTab()
      await step('vault-list', theme, scale, async () => { await openTab('moz-extension://' + FF_UUID + '/vault.html'); await size(1280, 800); await d.wait(until.elementLocated(By.css('.il-row, button.row')), 40000).catch(() => {}); await sleep(1200) }, 'whatever the vault tab shows after 40 s')
      await closeTab()
      await openTab('moz-extension://' + FF_UUID + '/popup.html'); await ask('lock'); await closeTab()
      await step('popup-lock', theme, scale, async () => { await popup(); await sleep(1000) })
      await closeTab()
    } catch (e) { fail('run', theme, scale, e) }
    await d.quit().catch(() => {})
  }
} finally { await d?.quit().catch(() => {}) }
writeFileSync(join(OUT, 'ff-manifest.json'), JSON.stringify({ generated: new Date().toISOString(), results }, null, 1))
console.log('RESULT ' + results.filter((r) => r.ok).length + '/' + results.length)
process.exit(0)
