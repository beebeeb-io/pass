// Real check for the component page (task 20), in Chrome (Playwright, channel chrome) and Firefox (geckodriver).
//   bun run fidelity/kit/build.ts && KIT_EVIDENCE=<dir> bun fidelity/kit/check.mjs chrome|firefox
// Serves this folder on localhost, drives real clicks, reads the system clipboard with pbpaste (macOS), waits 30 s twice.
import { chromium } from '../../node_modules/playwright-core/index.mjs'
import { spawn, execSync } from 'node:child_process'
import { writeFileSync, mkdirSync } from 'node:fs'
const EV = process.env.KIT_EVIDENCE ?? './kit-evidence'; mkdirSync(EV, { recursive: true })
const GD = process.env.GECKODRIVER ?? process.env.HOME + '/.cache/selenium/geckodriver/mac-arm64/0.37.1/geckodriver'
const server = Bun.serve({ port: 5199, hostname: '127.0.0.1', fetch: (r) => { const p = new URL(r.url).pathname; const f = Bun.file(import.meta.dir + '/' + (p === '/' ? 'index.html' : p.replace(/^\//, ''))); return f.size ? new Response(f) : new Response('no', { status: 404 }) } })
const THEME = process.env.KIT_THEME ?? 'dark'
const URL_ = 'http://localhost:5199/index.html?theme=' + THEME
// The extension holds clipboardWrite; a plain web page does not, and its timer-driven clear (no user gesture) would hang. So the page gets that permission here.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const pb = () => execSync('pbpaste', { encoding: 'utf8' })
const PW = 'kX7#mQ4-vR9!tZ2@wB6'
const which = process.argv[2]
let B
if (which === 'chrome') {
  const br = await chromium.launch({ channel: 'chrome', headless: false, args: ['--force-device-scale-factor=1'] })
  const ctx = await br.newContext({ viewport: { width: 1100, height: 900 }, deviceScaleFactor: 1, permissions: ['clipboard-read', 'clipboard-write'], colorScheme: THEME })
  const pg = await ctx.newPage(); await pg.goto(URL_); await pg.bringToFront()
  B = { ev: (js) => pg.evaluate(js), click: (s) => pg.locator(s).first().click(), shotEl: (s, p) => pg.locator(s).first().screenshot({ path: p }), shotPage: (p) => pg.screenshot({ path: p }), close: () => br.close(), ver: 'Chrome ' + br.version() }
} else {
  const gd = spawn(GD, ['--port', '4455'], { stdio: 'ignore' })
  const call = async (m, p, b) => { const r = await fetch('http://127.0.0.1:4455' + p, { method: m, headers: { 'content-type': 'application/json' }, body: b ? JSON.stringify(b) : undefined }); const j = await r.json(); if (j.value?.error) throw new Error(j.value.message); return j.value }
  await sleep(800)
  const s = await call('POST', '/session', { capabilities: { alwaysMatch: { browserName: 'firefox', 'moz:firefoxOptions': { binary: '/Applications/Firefox.app/Contents/MacOS/firefox', prefs: { 'layout.css.devPixelsPerPx': '1.0', 'dom.events.testing.asyncClipboard': true } } } } })
  const base = '/session/' + s.sessionId
  await call('POST', base + '/window/rect', { width: 1100, height: 1000, x: 20, y: 20 })
  await call('POST', base + '/url', { url: URL_ })
  const el = async (sel) => Object.values(await call('POST', base + '/element', { using: 'css selector', value: sel }))[0]
  const png = (b64, p) => writeFileSync(p, Buffer.from(b64, 'base64'))
  B = { ev: (js) => call('POST', base + '/execute/sync', { script: 'return (' + js + ')', args: [] }), click: async (sel) => { await call('POST', base + '/element/' + (await el(sel)) + '/click', {}) },
    shotEl: async (sel, p) => png(await call('GET', base + '/element/' + (await el(sel)) + '/screenshot'), p), shotPage: async (p) => png(await call('GET', base + '/screenshot'), p),
    close: async () => { await call('DELETE', base).catch(() => {}); gd.kill() }, ver: 'Firefox ' + s.capabilities.browserVersion }
}
const out = { browser: which, theme: THEME, version: B.ver }
const tag = which + '-' + THEME
const F = (n) => '#detail .cf:nth-child(' + n + ')'
try {
  await sleep(800)
  out.ready = await B.ev('document.body.dataset.ready')
  out.dpr = await B.ev('window.devicePixelRatio')
  out.field = await B.ev('(()=>{const f=document.querySelector("#detail .cf"),c=getComputedStyle(f),r=f.getBoundingClientRect();return {h:r.height,w:r.width,pt:c.paddingTop,pr:c.paddingRight,pb:c.paddingBottom,pl:c.paddingLeft,radius:c.borderRadius}})()')
  out.formField = await B.ev('(()=>{const f=document.querySelector("#form .ef"),c=getComputedStyle(f),r=f.getBoundingClientRect();return {h:r.height,pt:c.paddingTop,pl:c.paddingLeft}})()')
  await B.shotPage(EV + '/' + tag + '-kit-initial.png')
  await B.click(F(1) + ' .vl'); await sleep(250)
  out.userCopied = await B.ev('(()=>{const f=document.querySelector("' + F(1) + '");return {copied:f.classList.contains("copied"),chip:!f.querySelector(".cf-chip").hidden}})()')
  out.userClipboard = pb()
  await B.shotEl(F(1), EV + '/' + tag + '-field-username-copied.png')
  await sleep(2300)
  await B.click(F(2) + ' .vl'); await sleep(250)
  out.pwCopied = await B.ev('(()=>{const f=document.querySelector("' + F(2) + '");return {copied:f.classList.contains("copied"),chip:!f.querySelector(".cf-chip").hidden,masked:f.querySelector(".vl").classList.contains("dots")}})()')
  out.pwClipboardIsPassword = pb() === PW
  await B.shotEl(F(2), EV + '/' + tag + '-field-password-copied.png')
  await sleep(2300)
  await B.shotEl(F(2), EV + '/' + tag + '-field-password-masked.png')
  await B.click(F(2) + ' .cf-eye'); await sleep(250)
  out.reveal = await B.ev('(()=>{const f=document.querySelector("' + F(2) + '");const d=f.querySelector(".pw-d"),s=f.querySelector(".pw-s");return {text:f.querySelector(".vl").textContent,digitColor:d&&getComputedStyle(d).color,symbolColor:s&&getComputedStyle(s).color,mono:getComputedStyle(f.querySelector(".pw")).fontFamily,digits:f.querySelectorAll(".pw-d").length,symbols:f.querySelectorAll(".pw-s").length}})()')
  out.expected = await B.ev('(()=>{const m=(c)=>{const e=document.createElement("i");e.style.color=c;document.body.append(e);const v=getComputedStyle(e).color;e.remove();return v};return {digit:m("oklch(.8 .09 240)"),symbol:m("oklch(.78 .11 12)")}})()')
  await B.shotEl(F(2), EV + '/' + tag + '-field-password-revealed.png')
  await B.click(F(2) + ' .vl'); await sleep(250)
  out.revealedClickCopies = (await B.ev('document.querySelector("' + F(2) + '").classList.contains("copied")')) && pb() === PW
  const tPw = Date.now()
  await sleep(2400)
  await B.shotEl('#detail', EV + '/' + tag + '-detail-revealed.png')
  await B.shotEl('#form', EV + '/' + tag + '-form-fields.png')
  await B.click('#plus-btn'); await sleep(400)
  await B.shotPage(EV + '/' + tag + '-plus-menu.png')
  await sleep(Math.max(0, 31000 - (Date.now() - tPw)))
  out.hasFocus = await B.ev('document.hasFocus()')
  out.clipboardAfter30sOfPassword = JSON.stringify(pb())
  await B.click(F(1) + ' .vl'); await sleep(300)
  out.usernameCopiedAgain = pb()
  await sleep(31000)
  out.clipboardAfter30sOfUsername = pb()
} catch (e) { out.error = String(e) }
await B.close(); server.stop(true)
console.log(JSON.stringify(out, null, 1))
writeFileSync(EV + '/' + tag + '-result.json', JSON.stringify(out, null, 1))
process.exit(0)
