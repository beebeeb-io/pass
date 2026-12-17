// Extension fidelity capture: loads the unpacked dev build of extension/ (built against the local API) in Chromium with a
// persistent profile, signs in as seed account A, and shoots every state of the popup (360x560), the inline menu and the
// save/update prompts on a fixture login page, the verify window and the vault tab, light and dark.
//   bun run fidelity/ext/capture.ts [--only <regex on id>] [--list] [--out <dir>] [--no-build]
// Output: <out>/<id>-<theme>.png + manifest.json (default web/fidelity/out/ext). Local stack only.
// No app code is changed. A few states cannot be reached for real and are shown through a stub on the page's own messages
// (see `stubs` below); each such state says so in the manifest (`stubbed`).
import '../env.ts'
import { mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import type { BrowserContext, Page } from '@playwright/test'
import { launchExtension } from '../../e2e/ext/launch.ts'
import { gotoSettings, lockNow } from '../../e2e/lib/app.ts'
import { loadSeed, t } from '../lib.ts'
import { FIXTURE_HOSTS, fixturePage, startFixture } from './fixture.ts'

const here = dirname(fileURLToPath(import.meta.url))
const arg = (n: string) => { const i = process.argv.indexOf(n); return i < 0 ? undefined : process.argv[i + 1] }
const has = (n: string) => process.argv.includes(n)
const OUT = arg('--out') ? resolve(arg('--out')!) : join(here, '../out/ext')
const only = arg('--only') ? new RegExp(arg('--only')!) : undefined

type Theme = 'light' | 'dark'
type Surface = 'popup' | 'inline' | 'prompt' | 'verify' | 'vault'
type Mode = 'signed-out' | 'locked' | 'unlocked'
/** Messages to the service worker that a page answers itself: `reply` replaces the answer, `firstVault` moves that vault to the front of the real `vaults` answer. */
type Stubs = { reply?: Record<string, unknown>; firstVault?: string; tabUrl?: string; delay?: Record<string, number>; noCache?: boolean; platform?: string }
type Ctx = { ctx: BrowserContext; id: string; vaultUrl: string; fixture: string; theme: Theme; popup: (s?: Stubs) => Promise<Page>; web: (url: string) => Promise<Page>; vault: (hash?: string, init?: string) => Promise<Page>; op: (name: string, ...a: unknown[]) => Promise<any> }
type St = { id: string; group: string; screen: string; state: string; surface: Surface; need: Mode; stubbed?: string; unreachable?: string; measure?: (p: Page) => Promise<Record<string, unknown>>; reach: (c: Ctx) => Promise<Page> }

const VIEW: Record<Surface, { width: number; height: number }> = {
  popup: { width: 380, height: 600 }, inline: { width: 960, height: 600 }, prompt: { width: 960, height: 600 },
  verify: { width: 480, height: 600 }, vault: { width: 1280, height: 800 },
}
const settle = (p: Page, ms = 500) => p.waitForTimeout(ms)
const personal: Stubs = { firstVault: 'Personal' }
const siteTab = (url: string): Stubs => ({ ...personal, tabUrl: url })
/** The popup list is windowed (task 02): a row below the fold is not in the DOM, so search for it first. */
const clickRow = async (p: Page, title: string) => {
  const r = p.locator('button.row', { hasText: title }).first()
  await p.locator('button.row').first().waitFor()
  if (!(await r.isVisible().catch(() => false))) { await p.getByLabel('Search Pass').fill(title); await settle(p, 400) }
  await r.click()
}


// Pixel numbers read from the live DOM, stored in the manifest as `metrics` (the UI leg compares them with the frame's CSS).
type Ax = 'w' | 'h' | 'x' | 'y' | 'fs' | 'gap'
const m = (p: Page, spec: Record<string, [string, Ax, number?]>): Promise<Record<string, unknown>> => p.evaluate((sp) => {
  const o: Record<string, unknown> = {}
  for (const [k, [s, a, n]] of Object.entries(sp as Record<string, [string, string, number?]>)) {
    const all = document.querySelectorAll(s); const e = all[n ?? 0]
    if (!e) { o[k] = null; continue }
    const r = e.getBoundingClientRect()
    if (a === 'fs') o[k] = getComputedStyle(e).fontSize
    else if (a === 'gap') { const q = all[(n ?? 0) + 1]; o[k] = q ? +(q.getBoundingClientRect().top - r.bottom).toFixed(1) : null }
    else o[k] = +(a === 'w' ? r.width : a === 'h' ? r.height : a === 'x' ? r.x : r.y).toFixed(1)
  }
  return o
}, spec)
// PROBE=1 prints a class outline of what a selector holds (to find the right selectors for a measure).
const probe = async (p: Page, sel: string) => { if (!process.env.PROBE) return; console.log('PROBE', sel, await p.evaluate((s) => { const w = (e: Element, d: number): string => { const r = e.getBoundingClientRect(); const own = e.tagName.toLowerCase() + (e.className && typeof e.className === 'string' ? '.' + e.className.trim().split(/\s+/).join('.') : '') + ' ' + Math.round(r.width) + 'x' + Math.round(r.height); return '  '.repeat(d) + own + '\n' + (d < 4 ? [...e.children].slice(0, 6).map((c) => w(c, d + 1)).join('') : '') }; const e = document.querySelector(s); return e ? w(e, 0) : 'none' }, sel)) }
const popM = (p: Page) => m(p, { 'body w': ['body', 'w'], 'body h': ['body', 'h'], 'row h': ['button.row', 'h'], 'row tile w': ['button.row > :first-child', 'w'], 'row tile h': ['button.row > :first-child', 'h'], 'search h': ['.search', 'h'], 'chip h': ['.chip', 'h'], 'bar h': ['.bar', 'h'] })
const pageM = (p: Page) => m(p, { 'sidebar w': ['.side', 'w'], 'list column w': ['.listcol', 'w'], 'list row h': ['.il-row', 'h'], 'list row tile w': ['.il-row .il-av', 'w'], 'list row tile h': ['.il-row .il-av', 'h'], 'topbar h': ['.topbar', 'h'], 'search h': ['.searchbox', 'h'], 'detail tile w': ['.item .fav', 'w'], 'detail field h': ['.cf', 'h'], 'detail field gap': ['.cf', 'gap'], 'detail field w': ['.cf', 'w'], 'viewport w': ['body', 'w'] })
const detM = (p: Page) => m(p, { 'body w': ['body', 'w'], 'body h': ['body', 'h'], 'field h': ['.cf', 'h'], 'field gap': ['.cf', 'gap'], 'field w': ['.cf', 'w'], 'head tile w': ['.head .tile', 'w'] })
const edM = (p: Page) => m(p, { 'body w': ['body', 'w'], 'form w': ['form.ed', 'w'], 'field label box h': ['form.ed label', 'h'], 'field label box h (2nd)': ['form.ed label', 'h', 1], 'field gap': ['form.ed label', 'gap'], 'input h': ['form.ed label input', 'h'] })

// Every popup answers the password-health badge itself: the real report asks the breach service, which rate limits repeated runs and keeps the worker busy.
const NO_HEALTH = { ok: true, value: { weak: [], reused: [], http: [], missing2fa: [], old: [], breached: [] } }
const states: St[] = []
const add = (s: Omit<St, 'surface'> & { surface?: Surface }) => states.push({ surface: 'popup', ...s })

// ---- signed out (first: the session signs in after these) ----
add({ id: 'popup-signin', group: 'popup', screen: 'sign in', state: 'empty form', need: 'signed-out', reach: async (c) => { const p = await c.popup(); await p.getByRole('heading', { name: 'Sign in, or start a new vault.' }).waitFor(); return p } })
add({ id: 'popup-signin-filled', group: 'popup', screen: 'sign in', state: 'email and password typed', need: 'signed-out', reach: async (c) => {
  const p = await c.popup(); await p.getByLabel('Email').fill('ada@example.com'); await p.getByLabel('Account password').fill('correct horse battery'); return p } })
add({ id: 'popup-signin-wrong', group: 'popup', screen: 'sign in', state: 'server says no', need: 'signed-out', stubbed: 'signIn answers wrong_credentials (no account is hit)', reach: async (c) => {
  const p = await c.popup({ reply: { signIn: { ok: false, error: 'wrong_credentials' } } })
  await p.getByLabel('Email').fill('ada@example.com'); await p.getByLabel('Account password').fill('not the password'); await p.getByRole('button', { name: 'Sign in', exact: true }).click(); await p.locator('.lk-banner').waitFor(); return p } })
add({ id: 'popup-second-factor', group: 'popup', screen: 'two-step', state: 'code form', need: 'signed-out', stubbed: 'signIn answers second_factor', reach: async (c) => {
  const p = await c.popup({ reply: { signIn: { ok: true, value: 'second_factor' } } })
  await p.getByLabel('Email').fill('ada@example.com'); await p.getByLabel('Account password').fill('correct horse battery'); await p.getByRole('button', { name: 'Sign in', exact: true }).click(); await p.getByRole('heading', { name: 'Two-step verification' }).waitFor(); return p } })
add({ id: 'popup-not-enabled', group: 'popup', screen: 'not enabled', state: 'closed beta dead end', need: 'signed-out', stubbed: 'state answers not-enabled', reach: async (c) => {
  const p = await c.popup({ reply: { state: { ok: true, value: 'not-enabled' }, email: { ok: true, value: 'pf-c@example.com' } } }); await p.getByRole('button', { name: 'Check again' }).waitFor(); return p } })
add({ id: 'popup-phrase', group: 'popup', screen: 'unlock this device', state: 'master key once', need: 'signed-out', reach: async (c) => {
  const A = loadSeed().accounts.find((x) => x.id === 'A')!
  await c.op('signIn', A.email, A.password)
  const p = await c.popup(); await p.getByRole('heading', { name: 'Unlock this device' }).waitFor(); return p } })
add({ id: 'vault-welcome', group: 'vault tab', screen: 'welcome', state: 'first run', surface: 'vault', need: 'signed-out', reach: async (c) => { const p = await c.vault(); await p.getByRole('button', { name: t('auth.welcome.signin') }).waitFor(); return p } })
add({ id: 'vault-signin', group: 'vault tab', screen: 'sign in', state: 'empty form', surface: 'vault', need: 'signed-out', reach: async (c) => {
  const p = await c.vault(); await p.getByRole('button', { name: t('auth.welcome.signin') }).click(); await p.getByLabel(t('auth.field.email')).waitFor(); return p } })
add({ id: 'verify-waiting', group: 'verify window', screen: 'verify', state: 'waiting for the worker', surface: 'verify', need: 'signed-out', stubbed: 'chrome.runtime.connect answers nothing', reach: async (c) => verify(c, 'none') })
add({ id: 'verify-ready', group: 'verify window', screen: 'verify', state: 'password form for a site', surface: 'verify', need: 'signed-out', stubbed: 'chrome.runtime.connect answers ready (site gitforge.example.com)', reach: async (c) => verify(c, 'ready') })
add({ id: 'verify-wrong', group: 'verify window', screen: 'verify', state: 'wrong password, 2 tries left', surface: 'verify', need: 'signed-out', stubbed: 'chrome.runtime.connect answers ready then wrong', reach: async (c) => verify(c, 'wrong') })

async function verify(c: Ctx, mode: 'none' | 'ready' | 'wrong'): Promise<Page> {
  const init = `(() => { const orig = chrome.runtime.connect.bind(chrome.runtime); const mode = ${JSON.stringify(mode)};
    chrome.runtime.connect = (info) => { if (!info || info.name !== 'bb-verify') return orig(info); const ms = [], ds = [];
      const emit = (m) => setTimeout(() => ms.forEach((f) => f(m)), 30);
      return { postMessage: (m) => { if (m.t === 'hello' && mode !== 'none') emit({ t: 'ready', rp: 'gitforge.example.com' }); if (m.t === 'secret') emit({ t: 'wrong', left: 2 }) },
        onMessage: { addListener: (f) => ms.push(f) }, onDisconnect: { addListener: (f) => ds.push(f) }, disconnect() {} } } })()`
  const p = await c.vault('#verify=0123456789abcdef0123', init)
  await p.getByRole('heading', { name: 'Confirm it is you' }).waitFor()
  if (mode !== 'none') await p.locator('input[type=password]:not([disabled])').waitFor()
  if (mode === 'wrong') { await p.locator('input[type=password]').fill('wrong password'); await p.getByRole('button', { name: 'Verify' }).click(); await p.locator('.error:not([hidden])').waitFor() }
  return p
}

// ---- inline menu (signed out first would say "sign in"; these need an unlocked or locked worker) ----
const login = (c: Ctx, host?: string) => c.web(host ? `https://${host}/login` : `${c.fixture}/login`)
add({ id: 'inline-closed', group: 'inline menu', screen: 'login page', state: 'menu closed', surface: 'inline', need: 'unlocked', reach: async (c) => { const p = await login(c, FIXTURE_HOSTS.match); await settle(p, 800); return p } })
add({ id: 'inline-open-matches', group: 'inline menu', screen: 'menu', state: 'open, saved logins for this site', surface: 'inline', need: 'unlocked', reach: async (c) => {
  const p = await login(c, FIXTURE_HOSTS.match); await p.locator('#password').click(); await p.waitForTimeout(900); return p } })
add({ id: 'inline-open-search', group: 'inline menu', screen: 'menu', state: 'open, search typed, no result', surface: 'inline', need: 'unlocked', reach: async (c) => {
  const p = await login(c, FIXTURE_HOSTS.match); await p.locator('#password').click(); await p.waitForTimeout(900); await p.keyboard.type('zzz'); await settle(p, 300); return p } })
add({ id: 'inline-open-no-match', group: 'inline menu', screen: 'menu', state: 'open, no saved login for this site', surface: 'inline', need: 'unlocked', reach: async (c) => {
  const p = await login(c); await p.locator('#password').click(); await p.waitForTimeout(900); return p } })
add({ id: 'inline-open-generate', group: 'inline menu', screen: 'menu', state: 'sign-up page, generate a password', surface: 'inline', need: 'unlocked', reach: async (c) => {
  const p = await c.web(`${c.fixture}/signup`); await p.locator('#password').click(); await p.waitForTimeout(900); return p } })
add({ id: 'inline-locked', group: 'inline menu', screen: 'menu', state: 'open while Pass is locked', surface: 'inline', need: 'locked', reach: async (c) => {
  const p = await login(c, FIXTURE_HOSTS.match); await p.locator('#password').click(); await p.waitForTimeout(900); return p } })

// ---- save / update prompts ----
const submitForm = async (p: Page, user: string, pw: string) => {
  await p.locator('#username').fill(user); await p.locator('#password').fill(pw); await p.getByRole('button', { name: 'Sign in', exact: true }).click(); await p.waitForTimeout(1200)
}
add({ id: 'prompt-save', group: 'prompts', screen: 'save prompt', state: 'new login on a new site', surface: 'prompt', need: 'unlocked', reach: async (c) => {
  const p = await login(c, FIXTURE_HOSTS.fresh); await submitForm(p, 'ada@fresh.example', 'a-new-Password-7391'); return p } })
add({ id: 'prompt-update', group: 'prompts', screen: 'update prompt', state: 'known login, new password', surface: 'prompt', need: 'unlocked', reach: async (c) => {
  const p = await login(c, FIXTURE_HOSTS.match); await submitForm(p, 'ada', 'a-different-Password-5520'); return p } })

// ---- unlocked popup ----
add({ id: 'popup-list', group: 'popup', screen: 'items', state: 'all items, grouped', need: 'unlocked', reach: async (c) => { const p = await c.popup(personal); await p.locator('.list .row').first().waitFor(); await settle(p); return p } })
add({ id: 'popup-list-site', group: 'popup', screen: 'items', state: 'opened over a matching site: Suggested for this site and Recent', need: 'unlocked', stubbed: 'chrome.tabs.query answers a https://mail.example.com/login tab', measure: popM, reach: async (c) => {
  const p = await c.popup(siteTab('https://mail.example.com/login')); await p.getByText(/^Suggested for/).first().waitFor(); await settle(p); return p } })
add({ id: 'popup-list-small', group: 'popup', screen: 'items', state: 'a small vault (first vault)', need: 'unlocked', reach: async (c) => { const p = await c.popup(); await p.locator('.list .row').first().waitFor(); await settle(p); return p } })
add({ id: 'popup-search', group: 'popup', screen: 'items', state: 'search with results', need: 'unlocked', measure: popM, reach: async (c) => {
  const p = await c.popup(personal); await p.getByLabel('Search Pass').fill('bank'); await settle(p, 400); return p } })
add({ id: 'popup-search-none', group: 'popup', screen: 'items', state: 'search without results', need: 'unlocked', measure: popM, reach: async (c) => {
  const p = await c.popup(personal); await p.getByLabel('Search Pass').fill('zzzz'); await settle(p, 600); return p } })
add({ id: 'popup-filter-cards', group: 'popup', screen: 'items', state: 'type chip: Cards', need: 'unlocked', reach: async (c) => {
  const p = await c.popup(personal); await p.locator('.chip', { hasText: /^Cards$/ }).click(); await settle(p, 300); return p } })
add({ id: 'popup-empty', group: 'popup', screen: 'items', state: 'empty vault (a real empty vault, "Empty", made on first use)', need: 'unlocked', measure: popM, reach: async (c) => {
  if (!(await c.op('vaults')).some((v: { name: string }) => v.name === 'Empty')) await c.op('createVault', 'Empty')
  if (process.env.PROBE) { const ev = (await c.op('vaults')).find((v: { name: string }) => v.name === 'Empty'); try { console.log('EMPTYITEMS', JSON.stringify(await c.op('items', ev.id)).slice(0, 200)) } catch (e) { console.log('EMPTYITEMS ERR', String(e).slice(0, 200)) } }
  const p = await c.popup({ firstVault: 'Empty' }); await p.getByText(/(This|Your) vault is empty/).waitFor(); await settle(p, 400); return p } })
add({ id: 'popup-no-vaults', group: 'popup', screen: 'items', state: 'no vault yet', need: 'unlocked', stubbed: 'vaults answers []', reach: async (c) => {
  const p = await c.popup({ reply: { vaults: { ok: true, value: [] } } }); await p.getByText('No vaults yet').waitFor(); return p } })
add({ id: 'popup-error', group: 'popup', screen: 'items', state: 'could not load, Try again', need: 'unlocked', stubbed: 'vaults answers an error', reach: async (c) => {
  const p = await c.popup({ reply: { vaults: { ok: false, error: 'Could not reach the server. Check your connection.' } } }); await p.getByRole('button', { name: 'Try again' }).waitFor(); return p } })
add({ id: 'popup-item', group: 'popup', screen: 'item', state: 'login, password hidden', need: 'unlocked', reach: async (c) => {
  const p = await c.popup(personal); await clickRow(p, 'Northwind Mail'); await p.getByText('Encrypted on this device').waitFor(); await settle(p); return p } })
add({ id: 'popup-item-revealed', group: 'popup', screen: 'item', state: 'login, password revealed', need: 'unlocked', reach: async (c) => {
  const p = await openNorthwind(c); await p.locator('.cf[data-secret="1"] .cf-eye').first().click(); await settle(p, 300); return p } })
add({ id: 'popup-item-totp', group: 'popup', screen: 'item', state: 'login with a one-time code (ring counting down)', need: 'unlocked', reach: async (c) => {
  const p = await openNorthwind(c); await p.locator('.ringwrap').first().waitFor(); await settle(p, 600); return p } })
add({ id: 'popup-copy-toast', group: 'popup', screen: 'item', state: 'username copied', need: 'unlocked', reach: async (c) => {
  await c.ctx.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: `chrome-extension://${c.id}` }).catch(() => undefined)
  const p = await openNorthwind(c); await p.locator('.cf').first().click(); await settle(p, 400); return p } })
add({ id: 'popup-generator', group: 'popup', screen: 'generator', state: 'password', need: 'unlocked', measure: (p) => both(genM, colourOf)(p), reach: (c) => popGen()(c) })
add({ id: 'popup-generator-passphrase', group: 'popup', screen: 'generator', state: 'passphrase', need: 'unlocked', measure: (p) => genM(p), reach: (c) => popGen('Passphrase')(c) })
add({ id: 'popup-new', group: 'popup', screen: 'new item', state: 'pick a type (the + menu)', need: 'unlocked', reach: async (c) => {
  const p = await c.popup(personal); await p.locator('button.plus-btn').click(); await p.getByRole('menuitem').first().waitFor(); await settle(p, 300); return p } })
add({ id: 'popup-edit', group: 'popup', screen: 'edit item', state: 'edit a login (never saved)', need: 'unlocked', reach: async (c) => {
  const p = await openNorthwind(c); await p.locator('button.edit').click(); await p.locator('form.ed').waitFor(); await settle(p); return p } })
add({ id: 'popup-new-login', group: 'popup', screen: 'edit item', state: 'new login, empty', need: 'unlocked', reach: (c) => newFromPlus(/Login/, /^New login/)(c) })
add({ id: 'popup-health-badge', group: 'popup', screen: 'items', state: 'with the password-health dot on the menu', need: 'unlocked', stubbed: 'healthReport answers 4 issues (the real answer is rate limited on repeated runs)', reach: async (c) => {
  const rep = { ok: true, value: { weak: ['a', 'b', 'c'], reused: [['d', 'a']], http: [], missing2fa: [], old: [], breached: [] } }
  const p = await c.popup({ ...personal, reply: { healthReport: rep } }); await p.locator('button.hb .dot-red:not([hidden])').waitFor({ timeout: 8000 }); await settle(p, 300); return p } })
add({ id: 'popup-settings', group: 'popup', screen: 'settings', state: 'the popup has no settings screen (settings live in the vault tab)', need: 'unlocked', unreachable: 'no settings screen in popup.ts; see vault-settings', reach: async (c) => c.popup(personal) })

// ---- vault tab (unlocked) ----
add({ id: 'vault-linked', group: 'vault tab', screen: 'linked card', state: 'this browser is linked to <email> (first run after sign-in)', surface: 'vault', need: 'unlocked', reach: async (c) => {
  await c.op('setSetting', 'extLinkedShown', ''); const p = await c.vault(); await p.getByRole('heading', { name: /linked to/ }).waitFor(); return p } })
add({ id: 'vault-list', group: 'vault tab', screen: 'items', state: 'all items', surface: 'vault', need: 'unlocked', reach: async (c) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor(); await settle(p, 800); return p } })
add({ id: 'vault-item', group: 'vault tab', screen: 'item', state: 'login open', surface: 'vault', need: 'unlocked', reach: async (c) => {
  const p = await c.vault(); const l = p.getByRole('region', { name: t('itemlist.title') }); await l.waitFor(); await p.getByRole('navigation', { name: t('shell.nav.label') }).getByRole('button', { name: /^Personal/ }).first().click(); await l.getByText('Northwind Mail').first().click(); await settle(p, 800); return p } })
add({ id: 'vault-lock', group: 'vault tab', screen: 'lock screen', state: 'locked with password', surface: 'vault', need: 'unlocked', reach: async (c) => {
  const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor(); await lockNow(p); await settle(p, 500); return p } })


// ---- pass-ext-feel UI leg (L1): the new look, one state per design frame ----
const popupMenu = (cls: string, open: (p: Page) => Promise<void>) => async (c: Ctx) => { const p = await c.popup({ ...personal, ...(cls === 'x' ? {} : {}) }); await p.locator('.list .row, button.row').first().waitFor(); await settle(p, 400); await open(p); await p.locator('.pop.' + cls).waitFor(); await settle(p, 300); return p }
add({ id: 'popup-home', group: 'popup L1', screen: 'home', state: 'suggested for this site and Recent', need: 'unlocked', stubbed: 'chrome.tabs.query answers a https://mail.example.com/login tab', measure: popM, reach: async (c) => {
  const p = await c.popup(siteTab('https://mail.example.com/login')); await p.getByText(/Suggested for/).waitFor({ timeout: 4000 }).catch(() => undefined); await settle(p, 500); return p } }) // the minimal seed has no site URL, so the Suggested group may be absent
add({ id: 'popup-menu', group: 'popup L1', screen: 'hamburger menu', state: 'open', need: 'unlocked', measure: async (p) => ({ ...(await popM(p)), ...(await m(p, { 'menu w': ['.pop.main-menu', 'w'], 'menu item h': ['.pop.main-menu .pop-item', 'h'] })) }),
  reach: popupMenu('main-menu', (p) => p.locator('button.hb').first().click()) })
add({ id: 'popup-plus-menu', group: 'popup L1', screen: '+ menu', state: 'open', need: 'unlocked', measure: async (p) => ({ ...(await popM(p)), ...(await m(p, { 'menu w': ['[role=menu]', 'w'], 'menu item h': ['[role=menu] [role=menuitem]', 'h'] })) }),
  reach: async (c) => { const p = await c.popup(personal); await p.locator('button.row').first().waitFor(); await settle(p, 400); await p.locator('button.plus-btn').click(); await settle(p, 400); return p } })
add({ id: 'popup-vault-switcher', group: 'popup L1', screen: 'vault switcher', state: 'open', need: 'unlocked', measure: async (p) => ({ ...(await popM(p)), ...(await m(p, { 'menu w': ['.pop.vault-menu', 'w'], 'menu item h': ['.pop.vault-menu .pop-item', 'h'] })) }),
  reach: popupMenu('vault-menu', (p) => p.locator('button.vault-btn').click()) })
add({ id: 'popup-recent', group: 'popup L1', screen: 'recent', state: 'Recent chip, grouped by day', need: 'unlocked', measure: popM, reach: async (c) => {
  const p = await c.popup(personal); await p.locator('.chip', { hasText: /^Recent$/ }).click(); await settle(p, 500); return p } })
add({ id: 'popup-loading', group: 'popup L1', screen: 'loading', state: 'frame and skeleton rows before the list arrives', need: 'unlocked', stubbed: 'vaults and items answers are held back 6 s', measure: popM, reach: async (c) => {
  const p = await c.popup({ ...personal, noCache: true, delay: { vaults: 6000, items: 6000 } }); await p.locator('.skeleton').waitFor({ timeout: 4000 }); await probe(p, 'body'); return p } })
add({ id: 'popup-item-login', group: 'popup L1', screen: 'item', state: 'login, password hidden', need: 'unlocked', measure: detM, reach: async (c) => {
  const p = await c.popup(personal); await clickRow(p, 'Northwind Mail'); await settle(p, 500); return p } })
add({ id: 'popup-item-note', group: 'popup L1', screen: 'item', state: 'secure note', need: 'unlocked', measure: detM, reach: async (c) => {
  const p = await c.popup(personal); await clickRow(p, 'Passport scan locations'); await settle(p, 500); return p } })
add({ id: 'popup-item-card', group: 'popup L1', screen: 'item', state: 'payment card', need: 'unlocked', measure: detM, reach: async (c) => {
  const p = await c.popup(personal); await clickRow(p, 'Visa personal'); await settle(p, 500); return p } })
add({ id: 'popup-item-identity', group: 'popup L1', screen: 'item', state: 'identity', need: 'unlocked', measure: detM, reach: async (c) => {
  const p = await c.popup(personal); await clickRow(p, 'Ada (home)'); await settle(p, 500); return p } })
add({ id: 'popup-edit-reused', group: 'popup L1', screen: 'edit item', state: 'edit a login whose password is reused (Health banner)', need: 'unlocked', measure: (p) => both(edM2, outline('form.ed', 2))(p), reach: async (c) => {
  const p = await c.popup({ firstVault: 'Work', reply: { healthReport: undefined } }) // the real report: the banner needs Team wiki's reuse with Team chat
  await clickRow(p, 'Team wiki'); await p.locator('button.edit').click(); await p.locator('form.ed').waitFor(); await p.locator('form.ed .callout, form.ed [class*=callout]').first().waitFor({ timeout: 15000 }).catch(() => undefined); await settle(p, 600); return p } })
add({ id: 'popup-new-login-L1', group: 'popup L1', screen: 'edit item', state: 'new login, empty', need: 'unlocked', measure: (p) => both(edM2, outline('form.ed', 2))(p), reach: (c) => newFromPlus(/Login/, /^New login/)(c) })
add({ id: 'popup-new-card', group: 'popup L1', screen: 'edit item', state: 'new card', need: 'unlocked', measure: (p) => edM2(p), reach: (c) => newFromPlus(/Card/, /^New card/)(c) })
add({ id: 'popup-generator-pin', group: 'popup L1', screen: 'generator', state: 'PIN', need: 'unlocked', measure: (p) => genM(p), reach: (c) => popGen('PIN')(c) })
const colourOf = (p: Page) => p.evaluate(() => {
  const get = (sel: string) => { const e = document.querySelector(sel); return e ? getComputedStyle(e).color : null }
  const probeVar = (v: string) => { const d = document.createElement('i'); d.style.color = 'var(' + v + ')'; document.body.append(d); const c = getComputedStyle(d).color; d.remove(); return c }
  return { 'digit span colour': get('.pw-d'), '--pw-digit resolves to': probeVar('--pw-digit'), 'symbol span colour': get('.pw-s'), '--pw-symbol resolves to': probeVar('--pw-symbol'), 'digit spans': document.querySelectorAll('.pw-d').length, 'symbol spans': document.querySelectorAll('.pw-s').length }
})
add({ id: 'popup-generator-colours', group: 'popup L1', screen: 'generator', state: 'password with digits and symbols (the colour check)', need: 'unlocked', measure: colourOf, reach: async (c) => {
  const p = await c.popup(personal); await p.locator('button.plus-btn').click(); await p.getByRole('menuitem', { name: /Generate password/ }).click(); await p.locator('.gen-out:not(:empty)').waitFor(); await settle(p, 500); return p } })



// Site icons (task 41): logins with a known site go through the server's icon proxy (the local API runs from server branch pass-ext-feel/server-integ).
const iconM = (p: Page) => p.evaluate(() => { const f = [...document.querySelectorAll('.fav')]; const ic = f.filter((e) => e.classList.contains('has-icon')); const r = ic[0]?.getBoundingClientRect(); const im = ic[0]?.querySelector('img') as HTMLImageElement | null
  return { 'tiles': f.length, 'tiles with an icon': ic.length, 'icon tile w': r ? Math.round(r.width) : null, 'icon tile h': r ? Math.round(r.height) : null, 'img natural w': im?.naturalWidth ?? null, 'img src': im ? im.src.replace(/^[a-z-]+:\/\/[^/]+/, '<origin>').slice(0, 80) : null } })
add({ id: 'popup-icons', group: 'popup L1', screen: 'home', state: 'logins with a known site show the site icon', need: 'unlocked', measure: iconM, reach: async (c) => {
  const vs = await c.op('vaults'); const pv = vs.find((v: { name: string }) => v.name === 'Personal')
  const rows = await c.op('items', pv.id)
  let n = 0
  for (const [title, url] of [['GitHub', 'https://github.com'], ['Wikipedia', 'https://www.wikipedia.org'], ['Mozilla', 'https://www.mozilla.org']] as const) {
    if (rows.some((r: { item: { title: string } }) => r.item.title === title)) continue
    const id = '00000000-0000-4000-8000-' + String(900 + n++).padStart(12, '0')
    await c.op('saveItem', pv.id, id, { v: 2, type: 'login', title, created: Date.now(), updated: Date.now(), fields: [{ id: id.slice(0, -3) + '901', name: 'Username', kind: 'text', value: 'ada' }, { id: id.slice(0, -3) + '902', name: 'Password', kind: 'hidden', value: 'pw-' + title + '-Zx9!' }], sections: [], urls: [url], totp: undefined, notes: '', tags: [], favorite: false, pinned: false, passkeys: [], attachments: [] }, 0)
  }
  const p = await c.popup(personal); await p.locator('button.row').first().waitFor(); await settle(p, 4000); return p } })

// vault tab as the page (1280x800)
const vstub = (c: Ctx, s: Stubs) => c.vault('', stubInit({ ...s, reply: { healthReport: NO_HEALTH, ...s.reply } }))
const pageNav = (p: Page) => p.getByRole('navigation', { name: t('shell.nav.label') })
const openRow = async (c: Ctx, title: string) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); const l = p.getByRole('region', { name: t('itemlist.title') }); await l.waitFor()
  await pageNav(p).getByRole('button', { name: /^Personal/ }).first().click(); await l.getByText(title).first().click(); await settle(p, 800); return p
}
add({ id: 'vault-list-L1', group: 'vault tab L1', screen: 'items', state: 'all items, first one open', surface: 'vault', need: 'unlocked', measure: async (p) => { await probe(p, 'body'); return pageM(p) }, reach: async (c) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor(); await pageNav(p).getByRole('button', { name: /^Personal/ }).first().click(); await settle(p, 1000); return p } })
// vault switch (L2b): Personal, then the shared Studio vault, then back to Personal: the list must be Personal's again
const listTitles = (p: Page) => p.evaluate(() => [...document.querySelectorAll('.il-row')].slice(0, 8).map((r) => (r.textContent ?? '').trim().slice(0, 40)))
const activeNav = (p: Page) => p.evaluate(() => [...document.querySelectorAll('button.nav[aria-current="page"]')].map((b) => (b.textContent ?? '').trim()))
let switchM: Record<string, unknown> = {}
add({ id: 'vault-switch-back', group: 'vault tab L2b', screen: 'items', state: 'Personal -> Studio (shared) -> Personal', surface: 'vault', need: 'unlocked', measure: async () => switchM, reach: async (c) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor()
  await pageNav(p).getByRole('button', { name: /^Personal/ }).first().click(); await settle(p, 1500); const before = await listTitles(p)
  await pageNav(p).getByRole('button', { name: /^Studio/ }).first().click(); await settle(p, 1500); const studio = await listTitles(p); const studioNav = await activeNav(p)
  await pageNav(p).getByRole('button', { name: /^Personal/ }).first().click(); await settle(p, 1500); const after = await listTitles(p)
  switchM = { 'personal rows': before, 'studio rows': studio, 'studio nav': studioNav, 'back rows': after, 'back nav': await activeNav(p), 'list matches sidebar': JSON.stringify(before) === JSON.stringify(after) && JSON.stringify(studio) !== JSON.stringify(after) }
  return p } })
add({ id: 'vault-item-login', group: 'vault tab L1', screen: 'item', state: 'login', surface: 'vault', need: 'unlocked', measure: async (p) => { await probe(p, '.item'); return pageM(p) }, reach: (c) => openRow(c, 'Northwind Mail') })
add({ id: 'vault-item-note', group: 'vault tab L1', screen: 'item', state: 'note', surface: 'vault', need: 'unlocked', reach: (c) => openRow(c, 'Passport scan locations') })
add({ id: 'vault-item-card', group: 'vault tab L1', screen: 'item', state: 'card', surface: 'vault', need: 'unlocked', reach: (c) => openRow(c, 'Visa personal') })
add({ id: 'vault-item-identity', group: 'vault tab L1', screen: 'item', state: 'identity', surface: 'vault', need: 'unlocked', reach: (c) => openRow(c, 'Ada (home)') })
add({ id: 'vault-empty', group: 'vault tab L1', screen: 'items', state: 'empty vault (the real vault "Empty")', surface: 'vault', need: 'unlocked', measure: pageM, reach: async (c) => {
  if (!(await c.op('vaults')).some((v: { name: string }) => v.name === 'Empty')) await c.op('createVault', 'Empty')
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor()
  await pageNav(p).getByRole('button', { name: /^Empty/ }).first().click(); await settle(p, 1500); await probe(p, 'body'); return p } })
add({ id: 'vault-loading', group: 'vault tab L1', screen: 'items', state: 'loading skeleton', surface: 'vault', need: 'unlocked', stubbed: 'items answers are held back 10 s', measure: pageM, reach: async (c) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await vstub(c, { delay: { items: 10000 } }); await p.locator('.sk-row, .sk-list').first().waitFor({ timeout: 5000 }); await probe(p, 'body'); return p } })
add({ id: 'vault-health', group: 'vault tab L1', screen: 'health', state: 'Health page', surface: 'vault', need: 'unlocked', measure: async (p) => { await probe(p, '.hl'); return m(p, { 'card h': ['.hl-card', 'h'], 'card w': ['.hl-card', 'w'], 'row h': ['.hl-row', 'h'], 'sidebar w': ['.side', 'w'] }) }, reach: async (c) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor()
  await pageNav(p).getByRole('button', { name: /Health/ }).first().click(); await p.locator('.hl-card').first().waitFor({ timeout: 20000 }); await settle(p, 1500); return p } })

// wizard (vault.html#welcome, step kept in chrome.storage.local)
const wizard = (n: number) => async (c: Ctx) => {
  const p = await c.vault('#welcome')
  await p.evaluate((s) => (globalThis as any).chrome.storage.local.set({ 'wizard:step': s }), n); await p.reload(); await p.locator('.wz-rail').waitFor(); await settle(p, 800); return p
}
const wizM = (p: Page) => m(p, { 'rail w': ['.wz-rail', 'w'], 'title fs': ['.wz-body h1', 'fs'], 'title (any h) fs': ['.wz-body h1, .wz-body h2', 'fs'], 'rail step h': ['.wz-step', 'h'], 'viewport w': ['body', 'w'] })
add({ id: 'wizard-1', group: 'wizard', screen: 'welcome', state: 'step 1', surface: 'vault', need: 'signed-out', measure: async (p) => { await probe(p, '.wz-root'); return wizM(p) }, reach: wizard(1) })
add({ id: 'wizard-2', group: 'wizard', screen: 'your account', state: 'step 2', surface: 'vault', need: 'signed-out', measure: wizM, reach: wizard(2) })
add({ id: 'wizard-3', group: 'wizard', screen: 'desktop app', state: 'step 3', surface: 'vault', need: 'signed-out', measure: wizM, reach: wizard(3) })

// ---- pass-ext-feel UI leg (L2): auth and lock (23, 39), item and editors (22, 26), generator (27, 37), in-page cards (29, 38),
// settings panes (35), wizard steps 4-8 (31, 40). Each state also records its own numbers (measure) for ui-leg-L2.md.
/** A class outline of what `sel` holds (tag.class WxH, 3 levels): the frame comparison reads sizes from it. */
const outline = (sel: string, depth = 3) => async (p: Page) => ({ outline: await p.evaluate(([s, d]) => {
  const w = (e: Element, n: number): string => { const r = e.getBoundingClientRect(); const own = e.tagName.toLowerCase() + (typeof e.className === 'string' && e.className ? '.' + e.className.trim().split(/\s+/).join('.') : '') + ' ' + Math.round(r.width) + 'x' + Math.round(r.height); return '  '.repeat(n) + own + '\n' + (n < (d as number) ? [...e.children].slice(0, 12).map((x) => w(x, n + 1)).join('') : '') }
  const e = document.querySelector(s as string); return e ? w(e, 0) : 'none' }, [sel, depth] as const) })
/** Styles of a screen that draws its own CSS: adopted sheets (popup auth/lock, 23) and <style> elements (wizard steps, 40), plus a probe that the rules apply. */
const styleM = (probeSel: string, prop: string) => (p: Page) => p.evaluate(([s, pr]) => {
  const e = document.querySelector(s as string)
  return { 'adopted sheets': document.adoptedStyleSheets.length, 'style elements': document.querySelectorAll('style').length, ['probe ' + s + ' ' + pr]: e ? getComputedStyle(e).getPropertyValue(pr as string) : null }
}, [probeSel, prop] as const)
const both = (...fs: ((p: Page) => Promise<Record<string, unknown>>)[]) => async (p: Page) => Object.assign({}, ...(await Promise.all(fs.map((f) => f(p)))))
const DESK_ON = { desktopStatus: { ok: true, value: { host: true, paired: true, app: 'open' } } }
const lockM = (p: Page) => m(p, { 'body w': ['body', 'w'], 'h1 fs': ['h1', 'fs'], 'touch target w': ['.tid', 'w'], 'touch target h': ['.tid', 'h'], 'pin key w': ['.lk-keys button', 'w'], 'pin key h': ['.lk-keys button', 'h'], 'pin key gap': ['.lk-keys button', 'gap', 0], 'field h': ['.lk-field', 'h'], 'button h': ['.lk-go', 'h'], 'alt button h': ['.lk-alt', 'h'], 'h1 y': ['h1', 'y'], 'sub y': ['.lk-sub', 'y'], 'touch target y': ['.tid', 'y'], 'keys y': ['.lk-keys', 'y'], 'field y': ['.lk-field', 'y'], 'button y': ['.lk-go', 'y'] })
add({ id: 'popup-locked-touch', group: 'popup L2', screen: 'locked', state: 'Touch ID first (paired desktop app)', need: 'locked', stubbed: 'desktopStatus answers paired + app open; unlockWithDesktop answers cancelled', measure: both(lockM, styleM('.tid', 'width')), reach: async (c) => {
  const p = await c.popup({ reply: { ...DESK_ON, unlockWithDesktop: { ok: false, error: 'cancelled' } } }); await p.locator('button.tid:not([disabled])').waitFor(); await settle(p, 600); return p } })
add({ id: 'popup-locked-touch-prompting', group: 'popup L2', screen: 'locked', state: 'Touch ID asked by itself, sensor pulsing', need: 'locked', stubbed: 'desktopStatus answers paired + app open; unlockWithDesktop held back', measure: lockM, reach: async (c) => {
  const p = await c.popup({ reply: DESK_ON, delay: { unlockWithDesktop: 120000 } }); await p.locator('button.tid.on').waitFor(); await settle(p, 400); return p } })
add({ id: 'popup-locked-pw', group: 'popup L2', screen: 'locked', state: 'password (last resort)', need: 'locked', measure: both(lockM, styleM('.lk-go', 'height')), reach: async (c) => {
  const p = await c.popup(); await p.getByRole('heading', { name: 'Enter your password' }).waitFor(); await settle(p, 500); return p } })
add({ id: 'popup-locked-pin-keys', group: 'popup L2', screen: 'locked', state: 'PIN keypad', need: 'locked', stubbed: 'lockInfo answers pin:true', measure: lockM, reach: async (c) => {
  const p = await c.popup({ reply: { lockInfo: { ok: true, value: { pin: true, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false } } } }); await p.locator('.lk-keys').waitFor(); await settle(p, 400); return p } })
add({ id: 'popup-signin-offline', group: 'popup L2', screen: 'sign in', state: 'offline / server down', need: 'signed-out', stubbed: 'signIn answers a network error', measure: lockM, reach: async (c) => {
  const p = await c.popup({ reply: { signIn: { ok: false, error: 'Failed to fetch' } } })
  await p.getByLabel('Email').fill('ada@example.com'); await p.getByLabel('Account password').fill('correct horse battery'); await p.getByRole('button', { name: 'Sign in', exact: true }).click(); await p.locator('.lk-offline').waitFor(); return p } })
add({ id: 'popup-signin-L2', group: 'popup L2', screen: 'sign in', state: 'signed out, empty form', need: 'signed-out', measure: both(lockM, styleM('.lk-go', 'height')), reach: async (c) => {
  const p = await c.popup(); await p.getByRole('heading', { name: 'Sign in, or start a new vault.' }).waitFor(); await settle(p, 400); return p } })
add({ id: 'popup-offer', group: 'popup L2', screen: 'unlock faster offer', state: 'after a password unlock, Touch ID available but off', need: 'locked', stubbed: 'desktopStatus answers app found, not paired; navigator.platform reads MacIntel', measure: outline('.lk-offer', 2), reach: async (c) => {
  await c.op('setSetting', 'offer_snooze', 0)
  const q = await c.popup({ reply: { desktopStatus: { ok: true, value: { host: true, paired: false, app: 'open' } } }, platform: 'MacIntel' })
  await q.getByRole('heading', { name: 'Enter your password' }).waitFor(); await q.getByLabel('Account password').fill(loadSeed().accounts.find((x) => x.id === 'A')!.password)
  await q.getByRole('button', { name: 'Unlock' }).click(); await q.locator('.lk-offer').waitFor({ timeout: 20000 }); await settle(q, 400); return q } })

// item view and popup editors (22)
const openNorthwind = async (c: Ctx) => { const p = await c.popup(personal); await clickRow(p, 'Northwind Mail'); await p.locator('.cf').first().waitFor(); await settle(p, 500); return p }
add({ id: 'popup-item-copied', group: 'popup L2', screen: 'item', state: 'password copied (field says Copied)', need: 'unlocked', stubbed: 'clipboard write answered by the page (headless Chromium denies it)', measure: detM, reach: async (c) => {
  await c.ctx.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: `chrome-extension://${c.id}` }).catch(() => undefined)
  const p = await openNorthwind(c); await p.bringToFront(); await p.evaluate(() => { (navigator.clipboard as { writeText: (t: string) => Promise<void> }).writeText = async () => {} }) // headless Chromium denies the clipboard write (no focus), so no "Copied" ever showed; the page answers it itself
  // the pill lives 2 s (COPIED_MS): shoot while it shows
await p.locator('.cf[data-secret="1"] .cf-btn:not(.cf-eye)').first().click(); await p.locator('.cf.copied').first().waitFor({ timeout: 1500 }).catch(() => undefined); return p } })
add({ id: 'popup-item-shown', group: 'popup L2', screen: 'item', state: 'password revealed (digits and symbols coloured)', need: 'unlocked', measure: both(detM, colourOf), reach: async (c) => {
  const p = await openNorthwind(c); await p.locator('.cf[data-secret="1"] .cf-eye').first().click(); await settle(p, 400); return p } })
const newFromPlus = (word: RegExp, title: RegExp) => async (c: Ctx) => {
  const p = await c.popup(personal); await p.locator('button.plus-btn').click(); await p.getByRole('menuitem', { name: word }).first().click(); await p.locator('.ed-title, h1').filter({ hasText: title }).first().waitFor(); await settle(p, 500); return p }
const edM2 = (p: Page) => m(p, { 'body w': ['body', 'w'], 'form w': ['form.ed', 'w'], 'field h': ['form.ed .ef, form.ed .cf', 'h'], 'field h (2nd)': ['form.ed .ef, form.ed .cf', 'h', 1], 'field gap': ['form.ed .ef, form.ed .cf', 'gap'], 'input h': ['form.ed input', 'h'] })
add({ id: 'popup-new-note', group: 'popup L2', screen: 'edit item', state: 'new note', need: 'unlocked', measure: both(edM2, outline('form.ed', 2)), reach: newFromPlus(/Note/, /^New note/) })
add({ id: 'popup-new-identity', group: 'popup L2', screen: 'edit item', state: 'new identity', need: 'unlocked', measure: edM2, reach: newFromPlus(/Identity/, /^New identity/) })






// popup generator (37): the three tabs of the segmented control
const genM = (p: Page) => m(p, { 'body w': ['body', 'w'], 'tabs h': ['.gen-tabs', 'h'], 'value row h': ['.gen-valrow', 'h'], 'meter h': ['.gen-meter', 'h'], 'option row h': ['.gen-opt', 'h'], 'use button h': ['.gen-use', 'h'], 'value fs': ['.gen-out', 'fs'] })
const popGen = (tab?: string) => async (c: Ctx) => {
  const p = await c.popup(personal); await p.locator('button.plus-btn').click(); await p.getByRole('menuitem', { name: /Generate password/ }).click(); await p.locator('.gen-out:not(:empty)').waitFor()
  if (tab) { await p.locator('.gen-tabs').getByRole('button', { name: tab, exact: true }).click(); await settle(p, 300); await p.locator('.gen-out:not(:empty)').waitFor() }
  await settle(p, 500); return p }

// in-page cards (29, 38)
add({ id: 'inline-otp', group: 'inline L2', screen: '2FA card', state: 'one-time-code field on a site with a saved code', surface: 'inline', need: 'unlocked', reach: async (c) => {
  const p = await c.web(`https://${FIXTURE_HOSTS.match}/otp`); await p.waitForTimeout(2500); return p } })
add({ id: 'inline-open-search-hit', group: 'inline L2', screen: 'menu', state: 'search typed: results from other sites', surface: 'inline', need: 'unlocked', reach: async (c) => {
  const p = await login(c, FIXTURE_HOSTS.match); await p.locator('#password').click(); await p.waitForTimeout(900)
  await p.frameLocator('iframe[src*="inpage.html"]').getByRole('searchbox').or(p.frameLocator('iframe[src*="inpage.html"]').locator('input')).first().fill('bank'); await settle(p, 700); return p } })

// vault tab: lock and auth (39), editor (26), generator (27), settings panes (35)
const pageLockM = (p: Page) => m(p, { 'h1 fs': ['h1', 'fs'], 'lock card w': ['.lock-card', 'w'], 'field h': ['.lock-card .field, .lock-card .fld', 'h'], 'button h': ['.lock-card button.primary', 'h'], 'pin box w': ['.pin-row input', 'w'], 'pin box h': ['.pin-row input', 'h'], 'pin key w': ['.pin-key', 'w'], 'pin key h': ['.pin-key', 'h'], 'touch ring w': ['.lock-touch', 'w'], 'touch disc w': ['.lock-touch-core', 'w'], 'touch disc h': ['.lock-touch-core', 'h'], 'viewport w': ['body', 'w'] })
add({ id: 'vault-lock-pw', group: 'vault tab L2', screen: 'lock', state: 'password', surface: 'vault', need: 'locked', measure: both(pageLockM, outline('.lock-screen', 3)), reach: async (c) => {
  const p = await c.vault(); await p.getByRole('heading', { name: /^(Enter your password|Pass is locked)$/ }).waitFor(); await settle(p, 600); return p } })
add({ id: 'vault-lock-pin', group: 'vault tab L2', screen: 'lock', state: 'PIN', surface: 'vault', need: 'locked', stubbed: 'lockInfo answers pin:true', measure: pageLockM, reach: async (c) => {
  const p = await vstub(c, { reply: { lockInfo: { ok: true, value: { pin: true, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false } } } }); await p.getByRole('heading', { name: 'Enter your PIN' }).waitFor(); await settle(p, 600); return p } })
add({ id: 'vault-lock-touch', group: 'vault tab L2', screen: 'lock', state: 'Touch ID (paired desktop app)', surface: 'vault', need: 'locked', stubbed: 'desktopStatus answers paired + app open; unlockWithDesktop answers cancelled', measure: both(pageLockM, outline('.lock-screen', 3)), reach: async (c) => {
  const p = await vstub(c, { reply: { ...DESK_ON, unlockWithDesktop: { ok: false, error: 'cancelled' } } }); await p.getByRole('heading', { name: 'Pass is locked' }).waitFor(); await settle(p, 800); return p } })
const vaultNew = (word: string) => async (c: Ctx) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor()
  await pageNav(p).getByRole('button', { name: /^Personal/ }).first().click(); await settle(p, 500) // the seed's last vault is the shared read-only Studio: no New there
  await p.getByRole('button', { name: t('shell.newItem') }).first().click(); await p.getByRole('menuitem', { name: word, exact: true }).click(); await p.getByLabel(t('editor.title')).waitFor(); await settle(p, 600); return p }
const pageEdM = (p: Page) => m(p, { 'input h': ['main input[type=text], main input:not([type])', 'h'], 'title input h': ['main input', 'h'], 'field box h': ['main .field, main .ef', 'h'], 'field gap': ['main .field, main .ef', 'gap'], 'viewport w': ['body', 'w'] })
add({ id: 'vault-new-login', group: 'vault tab L2', screen: 'editor', state: 'new login', surface: 'vault', need: 'unlocked', measure: both(pageEdM, outline('main', 3)), reach: vaultNew('Login') })
add({ id: 'vault-new-card', group: 'vault tab L2', screen: 'editor', state: 'new card', surface: 'vault', need: 'unlocked', measure: pageEdM, reach: vaultNew('Card') })
add({ id: 'vault-edit-reused', group: 'vault tab L2', screen: 'editor', state: 'edit a login with a reused password', surface: 'vault', need: 'unlocked', measure: pageEdM, reach: async (c) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); const l = p.getByRole('region', { name: t('itemlist.title') }); await l.waitFor()
  await pageNav(p).getByRole('button', { name: /^Personal/ }).first().click(); await settle(p, 1500) // straight from the shared Studio vault the list kept Studio's items (seen twice)
  await pageNav(p).getByRole('button', { name: /^Work/ }).first().click(); await p.getByRole('button', { name: /^All items\s*17/ }).first().waitFor({ timeout: 20000 }).catch(() => undefined); await settle(p, 800)
  await p.getByRole('searchbox').first().fill('Team wiki'); await settle(p, 600); await l.getByText('Team wiki').first().click(); await settle(p, 600) // the list is windowed
  await p.getByRole('button', { name: t('item.edit'), exact: true }).first().click(); await p.getByLabel(t('editor.title')).waitFor(); await settle(p, 800); return p } })
const vaultGen = (tab?: string) => async (c: Ctx) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor()
  await pageNav(p).getByRole('button', { name: /^Personal/ }).first().click(); await settle(p, 500)
  await p.getByRole('button', { name: t('shell.newItem') }).first().click(); await p.getByRole('menuitem', { name: /Generat/ }).first().click(); await settle(p, 800)
  if (tab) { await p.getByRole('button', { name: tab, exact: true }).first().click(); await settle(p, 600) }
  return p }
add({ id: 'vault-gen-password', group: 'vault tab L2', screen: 'generator', state: 'password', surface: 'vault', need: 'unlocked', measure: colourOf, reach: vaultGen() })
add({ id: 'vault-gen-passphrase', group: 'vault tab L2', screen: 'generator', state: 'passphrase', surface: 'vault', need: 'unlocked', reach: vaultGen('Passphrase') })
add({ id: 'vault-gen-pin', group: 'vault tab L2', screen: 'generator', state: 'PIN', surface: 'vault', need: 'unlocked', reach: vaultGen('PIN') })
const setM = (p: Page) => m(p, { 'rail w': ['.set-nav', 'w'], 'rail link h': ['.set-link', 'h'], 'row h': ['.set-row', 'h'], 'row h (2nd)': ['.set-row', 'h', 1], 'row gap': ['.set-row', 'gap'], 'viewport w': ['body', 'w'] })
const pane = (key: string) => async (c: Ctx) => {
  await c.op('setSetting', 'extLinkedShown', 'done'); const p = await c.vault(); await p.getByRole('region', { name: t('itemlist.title') }).waitFor()
  await gotoSettings(p, t(`set2.nav.${key}`)); await settle(p, 900); return p }
for (const [key, what] of [['account', 'Account'], ['autolock', 'Unlock and security'], ['autofill', 'AutoFill'], ['appearance', 'Appearance'], ['desktop', 'Desktop app (not paired)'], ['data', 'Import and export'], ['about', 'About']] as const)
  add({ id: `vault-settings-${key}`, group: 'vault tab L2', screen: 'settings', state: what, surface: 'vault', need: 'unlocked', measure: key === 'autolock' ? both(setM, outline('main', 3)) : setM, reach: pane(key) })

// wizard steps 4-8 (31, 40): the step's own <style> must apply under the extension CSP
for (const [n, name] of [[4, 'unlock'], [5, 'toolbar'], [6, 'autofill'], [7, 'import'], [8, 'done']] as const)
  add({ id: `wizard-${n}`, group: 'wizard', screen: name, state: `step ${n}`, surface: 'vault', need: 'unlocked', measure: both(wizM, styleM('.wz-body h1', 'font-size'), outline('.wz-body', 3)), reach: wizard(n) })

// ---- locked popup (last: it locks the worker) ----
add({ id: 'popup-locked', group: 'popup', screen: 'locked', state: 'password form', need: 'locked', reach: async (c) => { const p = await c.popup(); await p.getByRole('heading', { name: 'Enter your password' }).waitFor(); return p } })
add({ id: 'popup-locked-wrong', group: 'popup', screen: 'locked', state: 'wrong password', need: 'locked', stubbed: 'unlock answers wrong_password', reach: async (c) => {
  const p = await c.popup({ reply: { unlock: { ok: false, error: 'wrong_password' } } }); await p.getByLabel('Account password').fill('nope'); await p.getByRole('button', { name: 'Unlock' }).click(); await p.locator('.lk-banner').waitFor(); return p } })
add({ id: 'popup-locked-pin', group: 'popup', screen: 'locked', state: 'PIN', need: 'locked', stubbed: 'lockInfo answers pin:true (the worker has no PIN tools, so a PIN cannot be set in the extension today)', reach: async (c) => {
  const p = await c.popup({ reply: { lockInfo: { ok: true, value: { pin: true, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false } } } }); await p.locator('.lk-keys').waitFor(); return p } })
add({ id: 'popup-locked-pin-wrong', group: 'popup', screen: 'locked', state: 'wrong PIN', need: 'locked', stubbed: 'lockInfo answers pin:true, unlockWithPin answers pin_wrong', reach: async (c) => {
  const p = await c.popup({ reply: { lockInfo: { ok: true, value: { pin: true, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false } }, unlockWithPin: { ok: false, error: 'pin_wrong' } } })
  await p.locator('.lk-keys').waitFor(); for (let i = 0; i < 6; i++) await p.locator('.lk-keys button', { hasText: /^1$/ }).click(); await p.locator('.lk-sub.bad').waitFor(); return p } })
add({ id: 'popup-locked-passkey', group: 'popup', screen: 'locked', state: 'passkey: Open Pass offered', need: 'locked', stubbed: 'lockInfo answers passkey:true', reach: async (c) => {
  const p = await c.popup({ reply: { lockInfo: { ok: true, value: { pin: false, passkey: true, attempts: 0, waitUntilMs: 0, sessionEnded: false } } } }); await p.getByRole('button', { name: 'Open Pass' }).waitFor(); return p } })
add({ id: 'popup-session-ended', group: 'popup', screen: 'locked', state: 'session ended, sign in again', need: 'locked', stubbed: 'lockInfo answers sessionEnded:true', reach: async (c) => {
  const p = await c.popup({ reply: { lockInfo: { ok: true, value: { pin: false, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: true } } } }); await p.getByRole('heading', { name: 'You were signed out' }).waitFor(); return p } })


// In-page cards: each card is an extension iframe placed at the field. Measure the iframe, the field and the card inside it.
const inpageM = async (p: Page): Promise<Record<string, unknown>> => {
  const o: Record<string, unknown> = {}
  const box = (b: { x: number; y: number; width: number; height: number } | null) => (b ? { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) } : null)
  const fields = ['#password', '#username']
  for (const f of fields) o['field ' + f] = box(await p.locator(f).first().boundingBox().catch(() => null))
  const frames = p.frames().filter((f) => /chrome-extension:\/\/.*(inpage|frame|card)/.test(f.url()))
  o['extension iframes'] = frames.length
  const list: unknown[] = []
  for (const f of frames) {
    const el = await f.frameElement().catch(() => null)
    const b = el ? box(await el.boundingBox()) : null
    const inner = await f.evaluate(() => { const r = document.body.getBoundingClientRect(); const cards = document.querySelectorAll('[role=dialog], .card, .menu, .kit, main, .sg'); return { bodyW: Math.round(r.width), bodyH: Math.round(r.height), text: (document.body.innerText || '').replace(/\s+/g, ' ').slice(0, 80), cards: cards.length } }).catch(() => null)
    list.push({ url: f.url().replace(/^chrome-extension:\/\/[a-z]+/, '<ext>'), iframe: b, inner })
  }
  o['iframes'] = list
  return o
}
for (const s of states) if (/^(inline|prompt)-/.test(s.id) && !s.measure) s.measure = inpageM

// States that stub the worker's answers (or hold them back) also leave a list cache behind that the next popup would paint: they run last, before the locked ones.
const LATE = /^(popup-empty|popup-no-vaults|popup-error|popup-health-badge|popup-loading|vault-empty|vault-loading|popup-filter-cards)$/
{ const late = [...states.filter((s) => LATE.test(s.id) && s.id !== 'popup-filter-cards'), ...states.filter((s) => s.id === 'popup-filter-cards')] /* the Cards chip is remembered by the popup, so it goes last */; const rest = states.filter((s) => !LATE.test(s.id)); const at = rest.findIndex((s) => s.id === 'popup-locked'); states.splice(0, states.length, ...rest.slice(0, at < 0 ? rest.length : at), ...late, ...(at < 0 ? [] : rest.slice(at))) }
if (has('--list')) { for (const s of states) console.log(`${s.id}\t${s.surface}\t${s.need}${s.stubbed ? '\tstub' : ''}${s.unreachable ? '\tunreachable' : ''}`); process.exit(0) }

// ---- run ----
const seed = loadSeed()
const A = seed.accounts.find((x) => x.id === 'A')!
const todo = states.filter((s) => !only || only.test(s.id))
if (!only) rmSync(OUT, { recursive: true, force: true })
mkdirSync(OUT, { recursive: true })
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
for (const f of new Bun.Glob('_failed-*.png').scanSync(OUT)) rmSync(join(OUT, f))
const fx = startFixture()
const L = await launchExtension({ headless: true, build: !has('--no-build') })
const { ctx } = L
for (const h of Object.values(FIXTURE_HOSTS)) await ctx.route(`https://${h}/**`, (r) => { const path = new URL(r.request().url()).pathname; return r.fulfill({ status: 200, contentType: 'text/html', body: fixturePage(path.includes('signup') ? 'signup' : path.includes('otp') ? 'otp' : 'login', h) }) })
const bus = await ctx.newPage()
await bus.goto(`chrome-extension://${L.extensionId}/popup.html`)
const op = async (name: string, ...a: unknown[]): Promise<any> => {
  for (let n = 0; ; n++) {
    const r = await bus.evaluate(([nm, args]) => (globalThis as any).chrome.runtime.sendMessage({ t: 'popup', op: nm, args }), [name, a] as [string, unknown[]])
    if (r?.ok) return r.value
    // the worker's wasm session is single-threaded: a page we just closed may still be mid-call
    if (n < 8 && /recursive use|aliasing/.test(r?.error ?? '')) { await sleep(600); continue }
    throw new Error(`${name}: ${r?.error ?? 'no answer'}`)
  }
}
const phrase = async () => { if (await op('needsPhrase')) await op('unlockWithPhrase', A.phrase.join(' '), A.password) }
async function ensure(mode: Mode) {
  const s = await op('state')
  if (mode === 'signed-out') { if (s !== 'signed-out') await op('signOut'); return }
  if (s === 'signed-out') { await op('signIn', A.email, A.password); await phrase() }
  if (mode === 'locked') { if ((await op('state')) === 'unlocked') await op('lock'); return }
  if ((await op('state')) === 'locked') { if (await op('needsPhrase')) await phrase(); else await op('unlock', A.password) }
}

type Shot = { theme: Theme; width: number; viewport: string; file: string }
const out: { id: string; group: string; screen: string; state: string; session: string; status: 'ok' | 'unreachable'; reason?: string; stubbed?: string; metrics?: Record<string, unknown>; shots: Shot[] }[] = []
function stubInit(s: Stubs): string {
  return `(() => { const S = ${JSON.stringify(s)}; const send = chrome.runtime.sendMessage.bind(chrome.runtime);
    chrome.runtime.sendMessage = (m, ...rest) => { const op = m && m.t === 'popup' ? m.op : undefined
      if (op && S.delay && S.delay[op]) { const ms = S.delay[op]; return new Promise((res) => setTimeout(res, ms)).then(() => send(m, ...rest)) }
      if (op && S.reply && S.reply[op] !== undefined) return Promise.resolve(S.reply[op])
      if (op === 'vaults' && S.firstVault) return send(m, ...rest).then((r) => r && r.ok ? { ok: true, value: [...r.value.filter((v) => v.name === S.firstVault), ...r.value.filter((v) => v.name !== S.firstVault)] } : r)
      return send(m, ...rest).then((r) => { if (r && r.ok === false) console.error('SWFAIL ' + op + ' ' + String(r.error).slice(0, 150)); return r }) }
    try { chrome.storage.session.remove(S.noCache ? ['popup:view', 'popup:list'] : ['popup:view']) } catch (e) {} // the popup reopens where it was left; every state starts at the list
    if (S.tabUrl) chrome.tabs.query = async () => [{ id: 1, url: S.tabUrl, active: true }]
    if (S.platform) Object.defineProperty(Navigator.prototype, 'platform', { get: () => S.platform }) })()`
}

for (const st of todo) {
  const rec: (typeof out)[number] = { id: st.id, group: st.group, screen: st.screen, state: st.state, session: st.need, status: 'ok', stubbed: st.stubbed, shots: [] }
  out.push(rec)
  try {
    if (st.unreachable) throw new Error(st.unreachable)
    for (const theme of ['light', 'dark'] as Theme[]) {
      await ensure(st.need)
      const open: Page[] = []
      const track = async (p: Page, v: { width: number; height: number }) => { open.push(p); await p.setViewportSize(v); await p.emulateMedia({ colorScheme: theme }); return p }
      const c: Ctx = {
        ctx, id: L.extensionId, vaultUrl: L.vaultUrl, fixture: fx.url, theme, op,
        popup: async (s = {}) => {
          const p = await track(await ctx.newPage(), VIEW.popup)
          if (process.env.PROBE) { p.on('console', (m) => { if (m.type() === 'error') console.log('CONSOLE', m.text().slice(0, 240)) }); p.on('pageerror', (e) => console.log('PAGEERROR', String(e).slice(0, 240))) }
          await p.addInitScript(stubInit({ ...s, reply: { healthReport: NO_HEALTH, ...s.reply } })); await p.goto(`chrome-extension://${L.extensionId}/popup.html`)
          // The worker's wasm session is single-threaded: a call that overlaps another (the health report of a page just closed) fails once. Load again.
          for (let n = 0; n < 4; n++) {
            await sleep(700)
            if (!(await p.locator('.error', { hasText: /recursive use|aliasing/ }).count())) break
            await sleep(1500); await p.reload()
          }
          return p
        },
        web: async (url) => {
          const p = await track(await ctx.newPage(), VIEW[st.surface === 'prompt' ? 'prompt' : 'inline'])
          await p.goto(url); await p.waitForLoadState('load'); await sleep(300); return p
        },
        vault: async (hash = '', init) => {
          const p = await track(await ctx.newPage(), VIEW[st.surface === 'verify' ? 'verify' : 'vault'])
          if (init) await p.addInitScript(init)
          await p.goto(L.vaultUrl + hash); return p
        },
      }
      try {
        const page = await st.reach(c)
        await sleep(200)
        if (st.measure && !rec.metrics) rec.metrics = await st.measure(page)
        const file = `${st.id}-${theme}.png`
        await page.screenshot({ path: join(OUT, file), animations: 'disabled' })
        const v = page.viewportSize()!
        rec.shots.push({ theme, width: v.width, viewport: st.surface, file })
      } catch (e) {
        const pg = open[open.length - 1]
        if (pg) await pg.screenshot({ path: join(OUT, `_failed-${st.id}-${theme}.png`) }).catch(() => {})
        if (pg && process.env.PROBE) console.log('FAILTEXT', ((await pg.locator('body').innerText().catch(() => '')) as string).replace(/\s+/g, ' ').slice(0, 300))
        throw e
      } finally { for (const p of open) await p.close().catch(() => {}); await sleep(800) }
    }
    console.log(`ok   ${st.id}`)
  } catch (e) {
    rec.status = 'unreachable'; rec.reason = String((e as Error).message).split('\n')[0]!.slice(0, 200)
    console.log(`FAIL ${st.id}: ${rec.reason}`)
  }
}

// An --only run keeps the other states of an earlier manifest.
let all = out
if (only) {
  try {
    const prev = JSON.parse((await Bun.file(join(OUT, 'manifest.json')).text())) as { states: typeof out }
    const order = states.map((s) => s.id)
    all = [...prev.states.filter((s) => !out.some((o) => o.id === s.id)), ...out].sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id))
  } catch { /* no earlier manifest */ }
}
const ok = all.filter((s) => s.status === 'ok').length
writeFileSync(join(OUT, 'manifest.json'), JSON.stringify({
  generated: new Date().toISOString(), surface: 'extension dev build, local stack',
  counts: { states: all.length, ok, unreachable: all.length - ok, stubbed: all.filter((s) => s.stubbed).length, pngs: all.reduce((n, s) => n + s.shots.length, 0) },
  states: all,
}, null, 2) + '\n')
console.log(`ok ${ok}/${all.length}  (${all.length - ok} unreachable)  -> ${OUT}`)
await L.close()
fx.stop()
process.exit(0)
