import { logoMark } from '../../ui/src/logo.ts'
import { errMessage } from '../../ui/src/pass.ts'
import { plainError } from '../../ui/src/pass/core.ts'
import { groupCode, filterItems, groupByLetter, viewOf, GROUP_LABEL, recentRows, usageKey, siteRows, subtitle, TYPE_LABEL } from '../../ui/src/list.ts'
import { blankItem, CONFLICT_MSG } from '../../ui/src/edit.ts'
import { leaveSignal, remotePass } from './remote.ts'
import { loadView, saveView } from './popup-state.ts'
import { lockOnLeave } from './immediate-lock.ts'
import { t } from '../../ui/src/i18n.ts'
import { pickBlock } from '../../ui/src/app/pick.ts'
import { listMetrics, windowedList } from '../../ui/src/app/vlist.ts'
import { DEFAULT_GEN } from '../../ui/src/pass.ts'
import type { GenOptions, HealthReport, Item, ItemRow, ItemType, LockInfo, UsedMap, Vault } from '../../ui/src/pass.ts'

const pass = remotePass()
lockOnLeave(leaveSignal)
const app = document.getElementById('app')!

function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Record<string, any> = {}, ...kids: (Node | string)[]) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (k === 'class') e.className = v
    else e.setAttribute(k, v)
  }
  e.append(...kids)
  return e
}
const lockup = () => {
  const mark = typeof document.createElementNS === 'function' ? logoMark(22) : h('span', { class: 'dot' })
  return h('div', { class: 'lockup', 'aria-label': 'Beebeeb Pass' }, mark, h('span', { class: 'wm' }, 'beebeeb', h('span', { class: 'io' }, '.io')), h('span', { class: 'product' }, 'PASS'))
}
const ICONS: Record<string, string> = {
  key: '<circle cx="8" cy="15" r="3.5"/><path d="m10.5 12.5 8-8M15 8l2.5 2.5"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M5 15V6.5A2.5 2.5 0 0 1 7.5 4H15"/>',
  eye: '<path d="M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>',
  'eye-off': '<path d="M3 3l18 18"/><path d="M10.6 5.7A10 10 0 0 1 12 5.5c6.4 0 10 6.5 10 6.5a17 17 0 0 1-3.2 3.9M6.4 7.4A16.5 16.5 0 0 0 2 12s3.6 6.5 10 6.5a9.6 9.6 0 0 0 4-.9"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>',
  card: '<rect x="3" y="5.5" width="18" height="13" rx="2.5"/><path d="M3 10h18M7 15h3"/>',
  identity: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><circle cx="9" cy="11" r="2"/><path d="M6 16c.6-1.4 1.8-2 3-2s2.4.6 3 2M14.5 10h4M14.5 13.5h3"/>',
  note: '<path d="M6 3.5h8l4 4V20a.5.5 0 0 1-.5.5h-11A.5.5 0 0 1 6 20Z"/><path d="M14 3.5v4h4M9 12h6M9 15.5h6"/>',
  edit: '<path d="M4 20h4L19 9a2.1 2.1 0 0 0-3-3L5 17Z"/><path d="m14.5 7.5 3 3"/>',
  open: '<path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>',
  lock: '<rect x="5" y="10.5" width="14" height="9.5" rx="2.5"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>',
  back: '<path d="m15 5-7 7 7 7"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  gen: '<path d="M20 12a8 8 0 1 1-2.5-5.8M20 4v4.5h-4.5"/>',
  shield: '<path d="M12 3.5 5 6v5.5c0 4.2 2.8 7.4 7 9 4.2-1.6 7-4.8 7-9V6Z"/>',
  send: '<path d="M21 3 10 14M21 3l-7 18-4-7-7-4Z"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 12.5h10L18 7M9 7V4.5h6V7"/>',
}
const SVGNS = 'http://www.w3.org/2000/svg'
function svgEl(tag: string, attrs: Record<string, string>): SVGElement {
  const e = document.createElementNS(SVGNS, tag)
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v)
  return e
}
/** Built with createElementNS from the static ICONS table (own keys only; vault data can name any type). */
function icon(name: string, size = 16): SVGSVGElement {
  const svg = svgEl('svg', { class: 'ic', width: String(size), height: String(size), viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.7', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' }) as SVGSVGElement
  const body = Object.hasOwn(ICONS, name) ? ICONS[name] : ''
  // ICONS values are our own self-closing <tag a="b"/> literals; no HTML parser (a Trusted Types sink) is involved.
  for (const [, tag, attrs] of body.matchAll(/<(\w+)((?:\s+[\w-]+="[^"]*")*)\s*\/>/g)) {
    svg.append(svgEl(tag, Object.fromEntries(Array.from(attrs.matchAll(/([\w-]+)="([^"]*)"/g), (m) => [m[1], m[2]]))))
  }
  return svg
}
const iconBtn = (name: string, label: string, on: () => void) =>
  h('button', { class: 'ib', type: 'button', title: label, 'aria-label': label, onclick: on }, icon(name))
const tile = (item: { title: string; type?: string }, big = false) =>
  h('span', { class: 'tile' + (big ? ' lg' : '') }, item.type && (item.type === 'login' || ICONS[item.type]) ? icon(item.type === 'login' ? 'key' : item.type, big ? 22 : 16) : (item.title.trim()[0] ?? '?').toUpperCase())

/** Countdown ring: the arc shrinks as the code ages, the number is seconds left. */
function ring(remaining: number, period: number) {
  const r = 11, c = 2 * Math.PI * r
  const circle = (cls: string, extra: Record<string, string> = {}) => svgEl('circle', { cx: '14', cy: '14', r: String(r), class: cls, ...extra })
  const svg = svgEl('svg', { width: '28', height: '28', viewBox: '0 0 28 28' })
  svg.append(circle('trk'), circle('arc', { 'stroke-dasharray': String(c), 'stroke-dashoffset': String(c * (1 - remaining / period)), transform: 'rotate(-90 14 14)' }))
  return h('span', { class: 'ring' + (remaining <= 5 ? ' low' : '') }, svg, h('b', {}, String(remaining)))
}
/** One code + ring that re-renders itself every second while attached. */
function totpLive(secret: string, mk: (code: string, ringEl: HTMLElement) => Node): HTMLElement {
  const box = h('span', { class: 'live' })
  const tick = async () => {
    if (!box.isConnected && box.dataset.seen) return clearInterval(timer)
    box.dataset.seen = '1'
    try { const st = await pass.totp(secret); box.replaceChildren(mk(st.code, ring(st.remaining, st.period))) }
    catch { box.replaceChildren(h('span', { class: 'bad' }, 'Invalid secret')); clearInterval(timer) }
  }
  const timer = setInterval(() => void tick(), 1000)
  void tick()
  return box
}
/** Escape on a sub-screen = its Back/Cancel. Set at sub-screen entry, cleared on every root render. */
let onEsc: (() => void) | undefined
/** The item detail on screen, if any: a vault change re-reads it (cleared by every other screen). */
let openDetail: { vaultId: string; id: string; back: () => void; refresh: (r: ItemRow) => void } | undefined
document.addEventListener?.('keydown', (e) => { if (e.key === 'Escape' && onEsc && !e.defaultPrevented) { e.preventDefault(); onEsc() } })
const show = (...n: Node[]) => {
  app.replaceChildren(h('div', { class: 'screen' }, ...n))
  if (!app.querySelector?.('.detail')) openDetail = undefined
  ;(app.querySelector?.('[autofocus]') as HTMLElement | null)?.focus?.()
}
const markBad = (el: HTMLElement, on = true) => on ? el.setAttribute('aria-invalid', 'true') : el.removeAttribute('aria-invalid')
function toast(msg: string) {
  const t = h('div', { class: 'toast' }, msg)
  document.body.append(t)
  setTimeout(() => t.remove(), 1500)
}

/** Where the popup is, saved on every change (popup-state.ts) so a reopen lands on the same screen. */
let vAccount = '', vVault: string | undefined, vType: string | undefined, vQ = '', vScroll = 0
type Where = 'list' | 'item' | 'new' | 'edit' | 'generator'
function track(screen: Where, vaultId = vVault, itemId?: string) {
  if (!vAccount) return
  void saveView({ account: vAccount, screen, vaultId, itemId, type: vType, q: vQ || undefined, scroll: vScroll || undefined, at: Date.now() })
}
const scroller = () => document.scrollingElement as HTMLElement | null | undefined
let scrollTimer: ReturnType<typeof setTimeout> | undefined
document.addEventListener?.('scroll', () => {
  if (!app.querySelector?.('.search')) return // only the list's own scroll
  vScroll = Math.round(scroller()?.scrollTop ?? 0)
  clearTimeout(scrollTimer)
  scrollTimer = setTimeout(() => track('list'), 200)
}, { passive: true })
function authForm(kind: 'sign-in' | 'unlock', email: string, sessionEnded = false) {
  const err = h('div', { class: 'error', hidden: '' })
  const em = h('input', { type: 'email', autocomplete: 'username', value: email, ...(kind === 'unlock' ? { readonly: '', hidden: '' } : email ? {} : { autofocus: '' }) })
  const pw = h('input', { type: 'password', autocomplete: 'current-password', placeholder: 'Password', ...(kind === 'unlock' || email ? { autofocus: '' } : {}) })
  const go = h('button', { class: 'primary', type: 'submit' }, kind === 'sign-in' || sessionEnded ? 'Sign in' : 'Unlock')
  const form = h('form', { class: 'screen bare' },
    ...(kind === 'unlock' ? [em] : [h('label', {}, 'Email', em)]), h('label', {}, 'Password', pw), err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      const out = await (kind === 'sign-in' ? pass.signIn(em.value.trim(), pw.value) : pass.unlock(pw.value))
      if (out === 'second_factor') return secondFactorScreen()
      await render()
    } catch (e) {
      err.textContent = plainError((e as Error).message, kind === 'unlock')
      err.removeAttribute('hidden')
      markBad(pw)
      go.removeAttribute('disabled')
      pw.focus()
    }
  })
  return form
}

const betaPill = () => h('span', { class: 'beta-pill' }, 'Beta')
/** The core's state() grows 'not-enabled' with ui 04; compare as a string so this file does not depend on the order of merges. */
const isNotEnabled = async () => ((await pass.state().catch(() => '')) as string) === 'not-enabled'
/** For catch sites: when the failure is Pass being off for this account, show that screen instead of the raw error. */
async function notEnabledInstead(): Promise<boolean> {
  if (!(await isNotEnabled())) return false
  await render()
  return true
}

async function notEnabledScreen() {
  const email = await pass.email().catch(() => '')
  show(lockup(), h('div', { class: 'not-enabled' },
    h('div', { class: 'title-row' }, h('h1', {}, 'Pass isn\'t enabled for your account yet'), betaPill()),
    h('p', { class: 'sub' }, 'Beebeeb Pass is in a closed beta. We turn it on for accounts one by one.'),
    ...(email ? [h('p', { class: 'sub email' }, email)] : []),
    h('button', { class: 'primary', type: 'button', onclick: () => void render() }, 'Check again'),
    h('button', { class: 'link', type: 'button', onclick: async () => { await pass.signOut(); await render() } }, 'Sign out')))
}

async function signInScreen() {
  show(lockup(), h('div', { class: 'title-row' }, h('h1', {}, 'Sign in to Pass'), betaPill()), h('p', { class: 'sub' }, 'One Beebeeb account for Drive, Pass, VPN, Chat and Mail.'),
    authForm('sign-in', await pass.email()))
}
const openVaultTab = () => void chrome.tabs.create({ url: chrome.runtime.getURL('vault.html') })
const errText = (e: unknown) => plainError((e as Error).message)

/** "Unlock with Beebeeb Pass desktop" when paired and the app answers; empty when the worker has no such op. */
async function desktopButton(): Promise<Node[]> {
  if (!pass.desktopStatus || !pass.unlockWithDesktop) return []
  const st = await pass.desktopStatus().catch(() => undefined)
  if (!st?.host || !st.paired || (st.app !== 'open' && st.app !== 'locked')) return []
  const msg = h('p', { class: 'sub', role: 'status' })
  const btn = h('button', { class: 'primary dk-unlock', type: 'button' }, icon('lock', 16), t('lockscreen.desktop'))
  btn.addEventListener('click', async () => {
    btn.setAttribute('disabled', ''); msg.textContent = t('lockscreen.desktopWait')
    try { await pass.unlockWithDesktop!(); await render() } catch (e) {
      btn.removeAttribute('disabled')
      { const m = (e as Error)?.message; msg.textContent = m === 'app_closed' ? t('lockscreen.desktopClosed') : m === 'own_session_unopened' ? t('lockscreen.desktopSignIn') : t('lockscreen.desktopFailed') }
    }
  })
  return [btn, msg]
}

/** Locked: PIN when one is set, else password. A passkey cannot be asked from the popup, so it opens the vault tab. */
async function unlockScreen(usePassword = false): Promise<void> {
  if (await pass.needsPhrase()) return phraseScreen()
  const info = await pass.lockInfo().catch((): LockInfo => ({ pin: false, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false }))
  const email = await pass.email()
  const dk = info.sessionEnded ? [] : await desktopButton()
  const out = (...n: Node[]) => show(h('div', { class: 'lockscreen' }, lockup(),
    h('h1', {}, 'Pass is locked'), ...dk, ...n),
    h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Use another account'))
  const openPass = () => h('button', { class: 'alt', type: 'button', onclick: openVaultTab }, icon('lock', 16), 'Open Pass')
  if (info.sessionEnded) return out(h('p', { class: 'sub' }, 'Your session ended. Enter your password to sign in again.'), authForm('unlock', email, true))
  if (info.pin && !usePassword) {
    const err = h('div', { class: 'error', hidden: '' })
    const pin = h('input', { class: 'pin', type: 'password', inputmode: 'numeric', maxlength: '6', autocomplete: 'off', autofocus: '', 'aria-label': 'PIN' })
    const go = async () => {
      pin.setAttribute('disabled', '')
      try { await pass.unlockWithPin(pin.value); await render() } catch (e) {
        const m = (e as Error).message
        if (m === 'pin_gone' || m === 'session_ended') return unlockScreen(true)
        let left = (e as Error & { attemptsLeft?: number }).attemptsLeft
        if (typeof left !== 'number' && m === 'pin_wrong') {
          const li = await pass.lockInfo().catch(() => undefined)
          if (li && li.attempts > 0) left = Math.max(0, 3 - li.attempts)
        }
        markBad(pin)
        err.textContent = m === 'pin_wrong' ? `Wrong PIN${typeof left === 'number' ? `, ${left} ${left === 1 ? 'try' : 'tries'} left` : ''}` : errText(e)
        err.removeAttribute('hidden'); pin.value = ''; pin.removeAttribute('disabled'); pin.focus()
      }
    }
    pin.addEventListener('input', () => { pin.value = pin.value.replace(/\D/g, ''); if (pin.value.length === 6) void go() })
    out(h('p', { class: 'sub' }, 'Enter your 6-digit PIN.'), pin, err,
      ...(info.passkey ? [openPass()] : []),
      h('button', { class: 'link', onclick: () => void unlockScreen(true) }, 'Use password'))
    return pin.focus()
  }
  out(h('p', { class: 'sub' }, 'Your vault is encrypted on this device.'), authForm('unlock', email),
    ...(info.passkey ? [openPass()] : []),
    ...(info.pin ? [h('button', { class: 'link', onclick: () => void unlockScreen() }, 'Use PIN')] : []))
}

/** First unlock on this device: signing in proves the password, but only the master key opens the vaults. */
function phraseScreen() {
  const err = h('div', { class: 'error', hidden: '' })
  const phrase = h('textarea', { rows: '3', autocomplete: 'off', spellcheck: 'false', autofocus: '' })
  const pw = h('input', { type: 'password', autocomplete: 'current-password' })
  // The worker holds the password typed at sign-in; the field appears only when it no longer does (password_needed).
  const go = h('button', { class: 'primary', type: 'submit' }, 'Unlock')
  const form = h('form', { class: 'screen bare' },
    h('label', {}, 'Master key (12 words)', phrase), err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      await pass.unlockWithPhrase(phrase.value, pw.value)
      await render()
    } catch (e) {
      if ((e as Error).message === 'password_needed' || /password_needed/.test(String((e as Error).message))) {
        if (!pw.isConnected) err.before(h('label', {}, 'Password', pw))
        err.textContent = 'Enter your password too, so this device can seal the key.'
        err.removeAttribute('hidden')
        go.removeAttribute('disabled')
        pw.focus()
        return
      }
      err.textContent = plainError((e as Error).message)
      err.removeAttribute('hidden')
      markBad(phrase)
      go.removeAttribute('disabled')
    }
  })
  show(lockup(), h('h1', {}, 'Unlock this device'),
    h('p', { class: 'sub' }, 'Enter your master key (12 words) once. It is sealed on this device, so later you only need your password.'),
    form, h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Cancel'))
}

function secondFactorScreen() {
  const err = h('div', { class: 'error', hidden: '' })
  const code = h('input', { type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code', autofocus: '' })
  const go = h('button', { class: 'primary', type: 'submit' }, 'Verify')
  const form = h('form', { class: 'screen bare' }, h('label', {}, 'Code', code), err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      await pass.verifySecondFactor(code.value.trim())
      await render()
    } catch (e) {
      err.textContent = plainError((e as Error).message)
      err.removeAttribute('hidden')
      go.removeAttribute('disabled')
      code.focus()
    }
  })
  show(lockup(), h('h1', {}, 'Two-step check'), h('p', { class: 'sub' }, 'Enter the 6-digit code from your app, or a backup code.'), form,
    h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Cancel'))
}

const isAuthDead = (e: unknown) => /\b401\b|unauthorized/i.test((e as Error)?.message ?? '')
/** The API said 401: the session was revoked elsewhere. Same screen as a known-ended session, never the raw body. */
async function sessionEndedScreen() {
  const email = await pass.email().catch(() => '')
  show(h('div', { class: 'lockscreen' }, lockup(), h('h1', {}, 'Pass is locked'),
    h('p', { class: 'sub' }, 'Your session ended. Enter your password to sign in again.'), authForm('unlock', email, true)),
    h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Use another account'))
}
/** Load failure: callout with title, body and one Try again. */
const errorView = (msg: string) => h('div', { class: 'error-view' },
  h('div', { class: 'callout bad', role: 'alert' }, icon('shield', 18), h('div', {}, h('b', {}, 'Could not load your vault'), h('span', {}, errText({ message: msg } as Error)))),
  h('button', { class: 'alt retry', onclick: () => render() }, 'Try again'))
const emptyState = (ic: string, title: string, body: string, ...act: Node[]) =>
  h('div', { class: 'empty-state' }, h('span', { class: 'tile' }, icon(ic, 22)), h('h2', {}, title), h('p', {}, body), ...act)
const VAULT_KEY = 'popup:vault'
const canWrite = (v: Vault) => v.role === 'owner' || v.role === 'editor'

/** A row of the windowed list: a section header, or an item (live: with its ItemRow; from the cache: title, type and subtitle only). */
type Entry = { k: 'h'; label: string } | { k: 'r'; id: string; title: string; type: string; sub?: string; r?: ItemRow; code?: boolean; first: boolean; last: boolean }
// Slot heights come from the tokens (listMetrics): a header, a row, and a row that closes a card (the card's gap below it).
const entryHeightOf = (m: { head: number; row: number; gap: number }) => (e: Entry) => (e.k === 'h' ? m.head : e.last ? m.row + m.gap : m.row)

/** What the popup showed last time (chrome.storage.session: in memory, gone with the browser): titles, types and subtitles
 *  only, never a field value or a secret. It paints at once on the next open and is replaced when the fresh list arrives. */
const LIST_CACHE = 'popup:list'
type ListCache = { account: string; vaults: Vault[]; vaultId: string; kinds: (ItemType | 'all' | 'codes')[]; entries: Entry[] }
const sessionStore = () => (chrome.storage as { session?: chrome.storage.StorageArea }).session
const readListCache = async (): Promise<ListCache | undefined> => {
  try { const c = (await sessionStore()?.get(LIST_CACHE))?.[LIST_CACHE] as ListCache | undefined; return c && Array.isArray(c.entries) && Array.isArray(c.vaults) ? c : undefined } catch { return undefined }
}
const clearListCache = () => { try { void sessionStore()?.remove(LIST_CACHE)?.catch?.(() => undefined) } catch { /* no session storage */ } }
/** Same, but resolves once it is gone (the next readListCache must not see it). */
const dropListCache = async () => { try { await sessionStore()?.remove(LIST_CACHE) } catch { /* no session storage */ } }
const T0 = typeof performance !== 'undefined' ? performance.now() : 0
declare const BB_E2E: string | undefined
/** Speed measurement contract: ms from script start to a list the user can use. E2E builds only. */
function markReady() {
  if (typeof BB_E2E !== 'string' || !BB_E2E || !document.body?.dataset || document.body.dataset.readyMs) return
  document.body.dataset.readyMs = String(Math.round(performance.now() - T0))
}
/** Stage timings for the speed runs (E2E builds only): ms from script start, read by measure.mjs as body.dataset.stages. */
function mark(stage: string) {
  if (typeof BB_E2E !== 'string' || !BB_E2E || !document.body?.dataset) return
  document.body.dataset.stages = (document.body.dataset.stages ? document.body.dataset.stages + ' ' : '') + stage + ':' + Math.round(performance.now() - T0)
}
const settle = <T,>(p: Promise<T>) => p.then((v) => ({ ok: true as const, v }), (e: unknown) => ({ ok: false as const, e }))
const pickVault = (vaults: Vault[], savedId: string | undefined) => vaults.find((v) => v.id === savedId) ?? vaults.find(canWrite) ?? vaults[0]

/** `early`: the list cache was read before the worker has said anything. The popup paints it at once and only then asks the worker whether
 *  it is still unlocked for the same account (a busy or waking worker can take 500 ms to answer even "state"); if not, the cache is dropped and render() starts over. */
type Settled<T> = { ok: true; v: T } | { ok: false; e: unknown }
type Early = { cache: ListCache; state: Promise<Settled<string>>; email: Promise<Settled<string>> }
async function vaultScreen(early?: Early) {
  const entryHeight = entryHeightOf(listMetrics())
  const account = early ? early.cache.account : await pass.email().catch(() => '')
  mark('email')
  const savedP = chrome.storage.local.get(VAULT_KEY).then((o) => o[VAULT_KEY] as string | undefined).catch(() => undefined)
  const tabP = (async () => { try { return (await chrome.tabs.query({ active: true, currentWindow: true }))[0]?.url ?? '' } catch { return '' /* no tab access */ } })()
  const vaultsP = settle(pass.vaults())
  const [saved0, cachedAll, view] = await Promise.all([savedP, early ? early.cache : readListCache(), loadView(account)])
  const saved = view?.vaultId ?? saved0
  vAccount = account
  if (view) { vType = view.type; vQ = view.q ?? ''; vScroll = view.scroll ?? 0 }
  mark('cache')
  const cached = cachedAll && cachedAll.account === account ? cachedAll : undefined
  // Start the vault's items and last uses now, on the vault shown last time; used when the fresh vault list agrees.
  const guess = cached && pickVault(cached.vaults, saved)
  const spec = guess && guess.id === cached!.vaultId ? { id: guess.id, items: settle(pass.items(guess.id)), used: settle(pass.lastUsed(guess.id)) } : undefined

  let vaults: Vault[] = cached?.vaults ?? []
  let vault: Vault | undefined = guess
  let rows: ItemRow[] | undefined
  let stale: Entry[] | undefined = spec ? cached!.entries : undefined
  let used: UsedMap = {}
  let here: ItemRow[] = []
  let kinds: (ItemType | 'all' | 'codes')[] = cached?.kinds ?? ['all']
  let type: ItemType | 'all' | 'codes' = (view?.type as ItemType | 'all' | 'codes' | undefined) ?? 'all'
  let q = view?.q ?? ''
  let restoring = view && view.screen !== 'list' ? view : undefined
  let mounted = false
  let freshDone!: () => void
  const fresh = new Promise<void>((r) => { freshDone = r })

  const open = (r: ItemRow) => itemScreen(vault!.id, r, showList)
  const pick = async (e: Entry & { k: 'r' }) => {
    if (e.r) return open(e.r)
    await fresh // a row painted from the cache: the real item arrives with the fresh list
    const r = rows?.find((x) => x.id === e.id)
    if (r) open(r)
  }
  const chips = h('div', { class: 'chips' })
  const list = h('div', { class: 'list' })
  const search = h('input', { type: 'search', placeholder: 'Search Pass', ...(q ? { value: q } : {}) })
  const chipLabel = (t: string) => (t === 'all' ? 'All' : t === 'codes' ? 'Codes' : GROUP_LABEL[t as ItemType])
  const drawChips = () => {
    if (!kinds.includes(type)) type = 'all' // a saved chip whose kind is gone
    chips.replaceChildren(...kinds.map((t) =>
      h('button', { class: 'chip' + (type === t ? ' on' : ''), onclick: () => { type = t; vType = t; vScroll = 0; drawChips(); redraw(); try { scroller()!.scrollTop = 0 } catch { /* no scroller */ } track('list') } }, chipLabel(t))))
  }
  const quickCopy = async (r: ItemRow) => {
    try { const st = await pass.totp(r.item.totp!); await navigator.clipboard.writeText(st.code); armClear(st.code); await pass.touch(); void pass.recordUse(vault!.id, r.id, usageKey(r.item), Date.now()); toast('Code copied') }
    catch { toast('Could not copy') }
  }
  const rowEl = (e: Entry & { k: 'r' }) => {
    const r = e.r, code = !!(e.code && r?.item.totp)
    return h('button', { class: 'row vl-r' + (e.code ? ' quick' : '') + (e.first ? ' first' : '') + (e.last ? ' last' : ''), title: e.code ? 'Copy code' : '',
      onclick: () => (code ? void quickCopy(r!) : void pick(e)) },
      tile({ title: e.title, type: e.type }), h('span', { class: 'txt' }, h('span', { class: 't' }, e.title),
        code ? totpLive(r!.item.totp!, (c) => h('span', { class: 's code' }, groupCode(c))) : h('span', { class: 's' }, r ? subtitle(r.item) : e.sub ?? '')),
      ...(code ? [totpLive(r!.item.totp!, (_c, rg) => rg), icon('copy', 15)] : []))
  }
  const headEl = (label: string) => h('div', { class: 'letter' }, label)
  let wl = windowedList<Entry>({ rows: [], height: entryHeight, render: (e) => (e.k === 'h' ? headEl(e.label) : rowEl(e)) })

  const grp = (label: string, rs: ItemRow[], code = false): Entry[] => [{ k: 'h', label },
    ...rs.map((r, i): Entry => ({ k: 'r', id: r.id, title: r.item.title, type: r.item.type, r, code, first: i === 0, last: i === rs.length - 1 }))]
  /** The list for the current chip and query; rows are drawn only when they scroll into view. */
  const entriesFor = (all: ItemRow[], ty: ItemType | 'all' | 'codes', query: string): Entry[] => {
    const shown = filterItems(all, ty === 'codes' ? 'all' : ty, query).filter((r) => ty !== 'codes' || r.item.totp)
    if (ty === 'codes') return shown.length ? grp('One-time codes', shown, true) : []
    // Only unfiltered "All": this site's matches, then Recent, above the full list.
    const pre: Entry[] = []
    if (ty === 'all' && !query.trim()) {
      const hereShown = shown.filter((r) => here.some((x) => x.id === r.id))
      if (hereShown.length) pre.push(...grp('For this site', hereShown))
      const rec = recentRows(shown, used).filter((r) => !hereShown.some((x) => x.id === r.id))
      if (rec.length) pre.push(...grp('Recent', rec))
    }
    // All: logins by letter, then Cards / Identities / Notes as their own sections. A single kind: by letter.
    const sections: [string, ItemRow[]][] = ty === 'all'
      ? (Object.keys(GROUP_LABEL) as ItemType[]).flatMap((k) => {
          const rs = shown.filter((r) => r.item.type === k)
          return !rs.length ? [] : k === 'login' ? groupByLetter(rs) : [[GROUP_LABEL[k], rs] as [string, ItemRow[]]]
        })
      : groupByLetter(shown)
    return [...pre, ...sections.flatMap(([l, rs]) => grp(l, rs))]
  }
  function redraw() {
    if (!mounted) return
    const es = rows ? entriesFor(rows, type, q) : stale
    if (!es) return
    if (!es.length) return list.replaceChildren(rows!.length
      ? emptyState('search', 'No match', 'Nothing matches what you typed.')
      : emptyState('key', 'Nothing here yet', 'This vault is empty.', ...(canWrite(vault!) ? [h('button', { class: 'primary', onclick: () => newScreen(vault!.id, showList) }, '+ Add an item')] : [])))
    wl.update(es)
    if (wl.el.parentNode !== list) list.replaceChildren(wl.el)
  }
  search.addEventListener('input', () => { q = search.value; vQ = q; redraw(); track('list') })

  const healthBadge = h('button', { class: 'ib health', type: 'button', hidden: '', title: 'Password health', 'aria-label': 'Password health', onclick: () => void chrome.tabs.create({ url: chrome.runtime.getURL('vault.html') }) })
  const top = () => h('div', { class: 'bar' }, lockup(),
    h('span', { class: 'bar-r' }, healthBadge, iconBtn('gen', 'Generator', () => generatorScreen(showList)),
      iconBtn('open', 'Open the full vault in a tab', openVaultTab), lockBtn(),
      ...(canWrite(vault!) ? [h('button', { class: 'primary newbtn', onclick: () => newScreen(vault!.id, showList) }, '+ New')] : [])))
  function showList() {
    onEsc = undefined
    const picker = vaults.length > 1 ? h('select', { class: 'vault-pick', 'aria-label': 'Vault', onchange: async (ev: Event) => {
      const id = (ev.target as HTMLSelectElement).value
      vVault = id; vScroll = 0; track('list', id)
      await chrome.storage.local.set({ [VAULT_KEY]: id }); await render() } },
      ...vaults.map((v) => { const o = h('option', { value: v.id }, v.name); if (v.id === vault!.id) o.selected = true; return o })) : undefined
    // a new .screen each time, so the windowed list is made again for its scroll container
    wl = windowedList<Entry>({ rows: [], height: entryHeight, render: (e) => (e.k === 'h' ? headEl(e.label) : rowEl(e)) })
    list.replaceChildren()
    mounted = true
    show(top(), ...(picker ? [picker] : []), h('div', { class: 'search' }, icon('search', 18), search), chips, list, ...(account ? [h('div', { class: 'account' }, `Signed in as ${account}`)] : []))
    drawChips(); redraw()
    track('list', vault!.id)
    if (vScroll) try { scroller()!.scrollTop = vScroll } catch { /* no scroller */ }
  }
  const sameFrame = (a: Vault[], b: Vault[]) => a.length === b.length && a.every((v, i) => v.id === b[i]!.id && v.name === b[i]!.name && v.role === b[i]!.role)

  if (spec && !restoring) { showList(); markReady(); mark('painted') } // the frame and the last list, before anything has been asked of the network

  if (early) { // painted (or not) from the cache: now the worker's word on it
    const [st, em] = await Promise.all([early.state, early.email])
    if (!st.ok || st.v !== 'unlocked' || !em.ok || em.v !== account) { await dropListCache(); return render() }
  }
  const vr = await vaultsP
  if (!vr.ok) {
    if (await notEnabledInstead()) return
    if (isAuthDead(vr.e)) return sessionEndedScreen()
    return show(lockup(), errorView((vr.e as Error).message))
  }
  if (!vr.v.length) {
    return show(lockup(), emptyState('key', 'No vaults yet', 'Create your first one in Pass.',
      h('button', { class: 'primary', onclick: openVaultTab }, 'Create a vault')), lockBtn())
  }
  const vault0 = pickVault(vr.v, saved)!
  const keepFrame = mounted && vault?.id === vault0.id && sameFrame(vaults, vr.v)
  vaults = vr.v; vault = vault0; vVault = vault0.id
  const ir = spec && spec.id === vault.id ? await spec.items : await settle(pass.items(vault.id))
  if (!ir.ok) {
    if (await notEnabledInstead()) return
    if (isAuthDead(ir.e)) return sessionEndedScreen()
    return show(lockup(), errorView((ir.e as Error).message))
  }
  rows = ir.v.filter((r) => viewOf(r.item) === 'active')
  const ur = spec && spec.id === vault.id ? await spec.used : await settle(pass.lastUsed(vault.id))
  used = ur.ok ? ur.v : {}
  const tabUrl = await tabP
  here = tabUrl ? siteRows(rows, tabUrl) : []
  const hasCodes = rows.some((r) => r.item.totp)
  kinds = ['all', ...(Object.keys(GROUP_LABEL) as ItemType[]).filter((t) => rows!.some((r) => r.item.type === t)), ...(hasCodes ? ['codes' as const] : [])]
  stale = undefined
  if (keepFrame) { q = search.value; drawChips(); redraw() } else showList()
  markReady()
  // Reopened on an item, the generator or a new-item form: back there; an item that is gone falls back to the list.
  const v = restoring
  restoring = undefined
  if (v && v.vaultId === vault.id) {
    const r = v.itemId ? rows.find((x) => x.id === v.itemId) : undefined
    if ((v.screen === 'item' || v.screen === 'edit') && r) open(r)
    else if (v.screen === 'new') newScreen(vault.id, showList)
    else if (v.screen === 'generator') generatorScreen(showList)
  }
  freshDone()
  // After the list is up: the password-health badge, and the cache for the next open.
  setTimeout(() => {
    void pass.healthReport(vaults.map((v) => v.id)).then((rep) => {
      const n = healthCount(rep)
      if (!n) return
      if (typeof BB_E2E === 'string' && BB_E2E && document.body?.dataset) document.body.dataset.healthMs = String(Math.round(performance.now() - T0))
      healthBadge.replaceChildren(icon('shield'), h('span', { class: 'badge' }, n > 99 ? '99+' : String(n)))
      healthBadge.setAttribute('title', `${n} password ${n === 1 ? 'issue' : 'issues'}`)
      healthBadge.removeAttribute('hidden')
    }).catch(() => { /* health is optional in the popup */ })
    try {
      const slim = entriesFor(rows!, 'all', '').map((e): Entry => e.k === 'h' ? e : { k: 'r', id: e.id, title: e.title, type: e.type, sub: e.r ? subtitle(e.r.item) : e.sub, first: e.first, last: e.last })
      const rec: ListCache = { account, vaults, vaultId: vault!.id, kinds, entries: slim }
      void sessionStore()?.set({ [LIST_CACHE]: rec })?.catch?.(() => undefined)
    } catch { /* no session storage */ }
  }, 0)
}

/** Items needing attention: each item counted once, however many checks it fails. */
export function healthCount(rep: HealthReport): number {
  return new Set([...rep.weak, ...rep.reused.flat(), ...rep.http, ...rep.missing2fa, ...rep.old, ...rep.breached]).size
}

type GenMode = 'password' | 'passphrase' | 'pin'
function generatorScreen(back: () => void) {
  onEsc = back
  track('generator')
  let mode: GenMode = 'password'
  const o: GenOptions = { ...DEFAULT_GEN }
  let words = 5, pinLen = 6, value = ''
  const out = h('div', { class: 'v big gen-out', 'aria-live': 'polite' })
  const err = h('div', { class: 'error', hidden: '' })
  const opts = h('div', { class: 'opts' })
  const make = async () => {
    err.setAttribute('hidden', '')
    try {
      value = mode === 'password' ? await pass.generate(o) : mode === 'passphrase' ? await pass.generatePassphrase(words, '-', true, true) : await pass.generatePin(pinLen)
      out.textContent = value
    } catch (e) { err.textContent = (e as Error).message; err.removeAttribute('hidden') }
  }
  const range = (label: string, min: number, max: number, v: number, on: (n: number) => void) => {
    const i = h('input', { type: 'range', min: String(min), max: String(max), value: String(v), 'aria-label': label })
    const n = h('span', {}, String(v))
    i.addEventListener('input', () => { on(Number(i.value)); n.textContent = i.value; void make() })
    return h('label', { class: 'range' }, h('span', {}, label + ' ', n), i)
  }
  const box = (key: 'lower' | 'upper' | 'digits' | 'symbols', text: string) => {
    const c = h('input', { type: 'checkbox' }); c.checked = o[key]
    c.addEventListener('change', () => { o[key] = c.checked; if (!(o.lower || o.upper || o.digits || o.symbols)) { o[key] = true; c.checked = true } void make() })
    return h('label', { class: 'ed-hide' }, c, text)
  }
  const tabs = h('div', { class: 'chips' })
  const draw = () => {
    tabs.replaceChildren(...(['password', 'passphrase', 'pin'] as GenMode[]).map((m) =>
      h('button', { class: 'chip' + (mode === m ? ' on' : ''), type: 'button', onclick: () => { mode = m; draw(); void make() } }, m === 'pin' ? 'PIN' : m[0]!.toUpperCase() + m.slice(1))))
    opts.replaceChildren(...(mode === 'password'
      ? [range('Length', 8, 40, o.length, (n) => { o.length = n }), h('div', { class: 'opts' }, box('lower', 'a-z'), box('upper', 'A-Z'), box('digits', '0-9'), box('symbols', '!@#'))]
      : mode === 'passphrase' ? [range('Words', 3, 10, words, (n) => { words = n })] : [range('Digits', 4, 12, pinLen, (n) => { pinLen = n })]))
  }
  show(h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Back'), lockBtn()),
    h('h1', {}, 'Generator'), h('p', { class: 'sub' }, 'Made on this device. Nothing is sent anywhere.'), tabs,
    h('div', { class: 'box gen' }, out, h('div', { class: 'actions' }, iconBtn('gen', 'New', () => void make()),
      iconBtn('copy', 'Copy', () => { if (value) void navigator.clipboard.writeText(value).then(() => pass.touch()).then(() => toast('Copied')) }))),
    err, opts)
  draw()
  void make()
}

const lockBtn = () => h('button', { class: 'ib', type: 'button', title: 'Lock', 'aria-label': 'Lock', onclick: async () => { await pass.lock(); await render() } }, icon('lock'))

/** A code copied from the popup arms the same 30 s clear the background runs. */
const armClear = (text: string) => { try { void chrome.runtime.sendMessage({ t: 'armClear', text }) } catch { /* no background */ } }
function itemScreen(vaultId: string, r: ItemRow, back: () => void) {
  onEsc = back
  track('item', vaultId, r.id)
  let it: Item = r.item
  const revealed = new Set<string>()
  const copy = async (value: string) => { await navigator.clipboard.writeText(value); await pass.touch(); void pass.recordUse(vaultId, r.id, usageKey(it), Date.now()); toast('Copied') }
  const sendLink = async () => {
    try {
      const l = await pass.sendCreate(vaultId, r.id, 86400, 1)
      await navigator.clipboard.writeText(l.url); await pass.touch(); toast('Send link copied (1 view, 24 h)')
    } catch (e) { toast(errMessage((e as Error).message) || 'Could not create link') }
  }
  const draw = () => {
    const field = (id: string, name: string, value: string, hidden: boolean) => {
      const shownHidden = hidden && !revealed.has(id)
      return h('div', { class: 'field' }, h('div', { class: 'k' }, name), h('div', { class: 'box' },
        h('div', { class: 'v' }, shownHidden ? '••••••••••••' : value),
        h('div', { class: 'actions' },
          ...(hidden ? [iconBtn(shownHidden ? 'eye' : 'eye-off', shownHidden ? 'Reveal' : 'Hide', () => { revealed.has(id) ? revealed.delete(id) : revealed.add(id); draw() })] : []),
          iconBtn('copy', 'Copy', () => void copy(value)))))
    }
    const code = (secret: string) => h('div', { class: 'field' }, h('div', { class: 'k' }, 'One-time code'),
      h('div', { class: 'box' }, totpLive(secret, (c, rg) => h('span', { class: 'codebox' }, h('span', { class: 'v big' }, groupCode(c)), rg)),
        h('div', { class: 'actions' }, iconBtn('copy', 'Copy code', () => void pass.totp(secret).then((st) => copy(st.code).then(() => armClear(st.code)))))))
    const scrolled = [document.scrollingElement, app.querySelector?.('.screen')].map((e) => (e as HTMLElement | null)?.scrollTop ?? 0)
    show(
      h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Back'),
        h('span', { class: 'bar-r' }, iconBtn('send', 'Copy a one-time Send link', () => void sendLink()), h('button', { class: 'edit', onclick: () => editScreen(vaultId, r, r.item.type, () => itemScreen(vaultId, r, back)) }, icon('edit', 14), 'Edit'), lockBtn())),
      h('div', { class: 'head detail' }, tile(it, true),
        h('div', {}, h('h1', {}, it.title), h('span', { class: 'tag' }, TYPE_LABEL[it.type] ?? it.type))),
      ...it.fields.map((f) => field(f.id, f.name, f.value, f.kind === 'hidden')),
      ...(it.totp ? [code(it.totp)] : []),
      ...it.urls.map((u, i) => field(`url${i}`, 'Website', u, false)),
      ...(it.notes ? [field('notes', 'Notes', it.notes, false)] : []),
      pickBlock(pass, vaultId, r, toast),
      h('p', { class: 'sub' }, `Changed ${new Date(it.updated).toLocaleString()}`),
      h('p', { class: 'note' }, icon('lock', 13), 'Encrypted on this device. Beebeeb can’t read this item.'),
    )
    ;[document.scrollingElement, app.querySelector?.('.screen')].forEach((e, i) => { if (e && scrolled[i]) (e as HTMLElement).scrollTop = scrolled[i]! })
  }
  openDetail = { vaultId, id: r.id, back, refresh: (next) => { r = next; it = next.item; draw() } }
  draw()
}

const TYPES: ItemType[] = ['login', 'card', 'identity', 'note']
function newScreen(vaultId: string, back: () => void) {
  onEsc = back
  track('new', vaultId)
  show(h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Back'), lockBtn()),
    h('h1', {}, 'New item'), h('p', { class: 'sub' }, 'What do you want to store?'),
    h('div', { class: 'group' }, ...TYPES.map((t) => h('button', { class: 'row', onclick: () => editScreen(vaultId, undefined, t, back) },
      tile({ title: TYPE_LABEL[t], type: t }), h('span', { class: 'txt' }, h('span', { class: 't' }, TYPE_LABEL[t]))))))
}

/** Edit or create an item: title, fields, websites, one-time secret, notes. Save pushes; a conflict keeps the draft on screen. */
function editScreen(vaultId: string, row: ItemRow | undefined, type: ItemType, back: () => void) {
  onEsc = back
  const draft: Item = row ? structuredClone(row.item) : blankItem(type)
  const shownPw = new Set<string>()
  let confirmDelete = false
  const err = h('div', { class: 'error', hidden: '' })
  const fail = (msg: string, conflict = false) => {
    err.replaceChildren(msg, ...(conflict ? [h('button', { class: 'link', type: 'button', onclick: () => void render() }, 'Reload')] : []))
    err.removeAttribute('hidden')
  }
  const input = (value: string, on: (v: string) => void, attrs: Record<string, string> = {}) => {
    const i = h('input', { type: 'text', value, autocomplete: 'off', spellcheck: 'false', ...attrs })
    i.addEventListener('input', () => on(i.value))
    return i
  }
  const draw = () => {
    const fields = draft.fields.map((f, n) => h('div', { class: 'ed-field' },
      h('div', { class: 'ed-line' },
        input(f.name, (v) => { f.name = v }, { placeholder: 'Name', 'aria-label': 'Field name' }),
        iconBtn('trash', 'Remove field', () => { draft.fields.splice(n, 1); draw() })),
      h('div', { class: 'ed-line' },
        input(f.value, (v) => { f.value = v }, { placeholder: 'Value', 'aria-label': `${f.name || 'Field'} value`, ...(f.kind === 'hidden' && !shownPw.has(f.id) ? { type: 'password' } : {}) }),
        ...(f.kind === 'hidden' ? [iconBtn(shownPw.has(f.id) ? 'eye-off' : 'eye', shownPw.has(f.id) ? 'Hide' : 'Reveal', () => { shownPw.has(f.id) ? shownPw.delete(f.id) : shownPw.add(f.id); draw() })] : []),
        h('label', { class: 'ed-hide' }, (() => { const c = h('input', { type: 'checkbox' }); c.checked = f.kind === 'hidden'; c.addEventListener('change', () => { f.kind = c.checked ? 'hidden' : 'text'; draw() }); return c })(), 'Hidden'))))
    const urls = draft.urls.map((u, n) => h('div', { class: 'ed-line' },
      input(u, (v) => { draft.urls[n] = v }, { placeholder: 'https://example.com', 'aria-label': 'Website' }),
      iconBtn('trash', 'Remove website', () => { draft.urls.splice(n, 1); draw() })))
    const notes = h('textarea', { rows: '3', 'aria-label': 'Notes' })
    notes.value = draft.notes
    notes.addEventListener('input', () => { draft.notes = notes.value })
    const save = h('button', { class: 'primary', type: 'submit' }, row ? 'Save' : 'Add')
    const form = h('form', { class: 'ed' },
      h('label', {}, 'Title', input(draft.title, (v) => { draft.title = v }, { autofocus: '' })),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Fields'), ...fields,
        h('button', { class: 'chip', type: 'button', onclick: () => { draft.fields.push({ id: crypto.randomUUID(), name: '', kind: 'text', value: '' }); draw() } }, '+ Add field')),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Websites'), ...urls,
        h('button', { class: 'chip', type: 'button', onclick: () => { draft.urls.push(''); draw() } }, '+ Add website')),
      ...(draft.type === 'login' ? [h('label', {}, 'One-time code secret', input(draft.totp ?? '', (v) => { draft.totp = v }, { placeholder: 'Base32 secret or otpauth:// link', type: 'password' }))] : []),
      h('label', {}, 'Notes', notes), err, save,
      ...(row ? [confirmDelete
        ? h('div', { class: 'ed-del' }, h('span', {}, 'Delete this item for good?'),
            h('button', { class: 'danger', type: 'button', onclick: del }, 'Delete'), h('button', { class: 'link', type: 'button', onclick: () => { confirmDelete = false; draw() } }, 'Keep'))
        : h('button', { class: 'danger-link', type: 'button', onclick: () => { confirmDelete = true; draw() } }, icon('trash', 14), 'Delete item')] : []))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      save.setAttribute('disabled', '')
      try {
        if (row) await pass.saveItem(vaultId, row.id, draft, row.revision)
        else await pass.createItem(vaultId, draft)
        await render()
      } catch (e) {
        if (await notEnabledInstead()) return
        const m = (e as Error).message
        fail(m, m === CONFLICT_MSG)
        save.removeAttribute('disabled')
      }
    })
    show(h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Cancel'), lockBtn()),
      h('div', { class: 'head' }, tile({ title: draft.title || '?', type: draft.type }, true), h('div', {}, h('h1', {}, row ? 'Edit item' : `New ${TYPE_LABEL[draft.type].toLowerCase()}`))),
      form)
  }
  const del = async () => {
    try { await pass.deleteItem(vaultId, row!.id, row!.revision); await render() }
    catch (e) { if (await notEnabledInstead()) return; const m = (e as Error).message; confirmDelete = false; draw(); fail(m, m === CONFLICT_MSG) }
  }
  draw()
}

async function render() {
  onEsc = undefined
  // Asked at once, in parallel with the storage read: the cache paints without waiting for the worker (see Early).
  const askState = settle(pass.state())
  const cache = await readListCache()
  if (cache) { await vaultScreen({ cache, state: askState, email: settle(pass.email()) }); return }
  const sr = await askState
  if (!sr.ok) throw sr.e
  const s = sr.v
  mark('state')
  if (s !== 'unlocked') clearListCache()
  if (s === 'signed-out') await signInScreen()
  else if ((s as string) === 'not-enabled') await notEnabledScreen()
  else if (s === 'locked') await unlockScreen()
  else await vaultScreen()
}

// Another device changed a vault: re-render, only while the plain list is shown (never over a form or a sign-in).
chrome.runtime.onMessage?.addListener((m, sender) => {
  if (sender.id !== chrome.runtime.id || m?.t !== 'bb-vault-changed') return false
  if (openDetail && app.querySelector('.detail')) void refreshDetail().catch(() => undefined)
  else if (!onEsc && app.querySelector('.search')) void render().catch(() => undefined)
  return false
})

/** Re-read the open item after a vault change, keeping scroll and revealed fields; gone or trashed: fresh list. */
async function refreshDetail() {
  const d = openDetail
  if (!d) return
  const next = (await pass.items(d.vaultId)).find((x) => x.id === d.id)
  if (openDetail !== d) return // the user moved on meanwhile
  if (!next || viewOf(next.item) !== 'active') return render()
  d.refresh(next)
}

render().catch(async (e) => { if (await notEnabledInstead().catch(() => false)) return; if (isAuthDead(e)) return sessionEndedScreen(); show(lockup(), errorView(String(e))) })
