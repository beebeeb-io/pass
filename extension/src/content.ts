// Content script (top frame only): detects login / sign-up fields, shows the inline Beebeeb Pass menu, fills on a
// trusted click, and offers to save or update after a submit. A page can observe and script its own DOM, so nothing
// from the vault is drawn before a trusted pointer or key gesture on a field, and the menu offers logins (and one-time
// codes) for this exact site only. The closed shadow root is not a secrecy boundary; the guards are: top layer, !important
// host styles, opacity and elementFromPoint checks, a 500 ms click delay. Cards and identities are never offered here.
import { logoMark } from '../../ui/src/logo.ts'
import { classify, formKind } from '../../ui/src/detect.ts'
import type { FieldInfo, Role } from '../../ui/src/detect.ts'
import { classifyFill, clickSafe, fillableBox, opensMenu, pickNewPassword } from './detect.ts'
import type { FillKind, FillRole, KindMsg, KindReply } from './detect.ts'
import { anchorState } from './card-anchor.ts'
import { startPasskeyBridge } from './passkeys-content.ts'
import type { FillPickMsg, MenuItem, Msg, Reply } from './messages.ts'

const send = (m: Msg): Promise<Reply> =>
  new Promise((res) => {
    try { chrome.runtime.sendMessage(m, (r: Reply | undefined) => res(chrome.runtime.lastError || !r ? { ok: false, error: 'unavailable' } : r)) }
    catch { res({ ok: false, error: 'unavailable' }) }
  })

const sendKind = (m: KindMsg): Promise<KindReply> => send(m as unknown as Msg) as unknown as Promise<KindReply>

function info(el: HTMLInputElement): FieldInfo {
  const lbl = el.labels?.[0]?.textContent ?? ''
  return { type: (el.type || 'text').toLowerCase(), name: el.name, id: el.id, autocomplete: el.autocomplete,
    placeholder: el.placeholder, label: `${el.getAttribute('aria-label') ?? ''} ${lbl}`.trim(), maxLength: el.maxLength,
    inputMode: el.inputMode.toLowerCase(), splitBox: el.maxLength === 1 && inSplitRun(el), credsInForm: credsInForm(el) }
}
/** The form (or page) holds a password field or another username-like field. */
function credsInForm(el: HTMLInputElement): boolean {
  return inputsIn(scopeOf(el)).some((i) => i !== el && i.type !== 'hidden' && visible(i) && (i.type === 'password' ||
    /user|login|e-?mail|account|identifier/.test(`${i.name} ${i.id} ${i.autocomplete}`.toLowerCase())))
}
/** A run of 4..8 adjacent visible single-character inputs (a code split over boxes) that contains `el`. */
function inSplitRun(el: HTMLInputElement): boolean {
  const boxType = (i: HTMLInputElement) => ['text', 'tel', 'number', ''].includes((i.type || 'text').toLowerCase())
  const all = inputsIn(scopeOf(el)).filter((i) => i.type !== 'hidden')
  const at = all.indexOf(el)
  if (at < 0) return false
  const box = (i: HTMLInputElement | undefined) => !!i && i.maxLength === 1 && boxType(i) && !i.disabled && !i.readOnly && visible(i)
  let lo = at, hi = at
  while (box(all[lo - 1])) lo--
  while (box(all[hi + 1])) hi++
  const n = hi - lo + 1
  return n >= 4 && n <= 8
}
const visible = (el: HTMLElement) => {
  const r = el.getBoundingClientRect(), chain: CSSStyleDeclaration[] = []
  for (let n: Element | null = el; n; n = n.parentElement) chain.push(getComputedStyle(n))
  return fillableBox(r.width, r.height, chain)
}
const roleOf = (el: Element): Role => (el instanceof HTMLInputElement && !el.disabled && !el.readOnly && visible(el) ? classify(info(el)) : null)
const fillRoleOf = (el: Element): FillRole | null => (el instanceof HTMLInputElement && !el.disabled && !el.readOnly && visible(el) ? classifyFill(info(el)) : null)
const scopeOf = (el: HTMLElement): ParentNode => el.closest('form') ?? document
const inputsIn = (scope: ParentNode) => [...scope.querySelectorAll('input')] as HTMLInputElement[]

function setValue(el: HTMLInputElement, v: string) {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
  set.call(el, v)
  el.dispatchEvent(new Event('input', { bubbles: true }))
  el.dispatchEvent(new Event('change', { bubbles: true }))
}

const AMBER = 'oklch(.82 .17 84)'
// ---- shadow UI (board style: paper / ink / amber, Inter, one amber primary) ----
const CSS = `
:host{all:initial}
*{box-sizing:border-box;font:13px/1.4 'BB Inter',Inter,ui-sans-serif,system-ui,sans-serif}
.card{position:fixed;z-index:2147483647;background:oklch(.985 .004 85);color:oklch(.18 .01 70);border:1px solid oklch(.90 .008 82);
 border-radius:10px;box-shadow:0 8px 28px rgba(0,0,0,.14);width:320px;overflow:hidden}
@media(prefers-color-scheme:dark){.card{background:oklch(.20 .012 72);color:oklch(.92 .006 85);border-color:oklch(.30 .012 72)}}
.hd{display:flex;align-items:center;gap:8px;height:36px;padding:0 12px;font-weight:600;border-bottom:1px solid oklch(.90 .008 82)}
.dot{width:16px;height:16px;border-radius:5px;background:oklch(.82 .17 84);color:oklch(.18 .01 70);display:grid;place-items:center;font-weight:700;font-size:10px;line-height:1}
.hd .io{color:oklch(.72 .16 80);font-weight:600}.hd .p{font-family:'BB Mono',ui-monospace,monospace;font-size:10px;letter-spacing:.06em;text-transform:uppercase}
.hd .p{color:oklch(.52 .01 78);font-weight:500}
button{all:unset;box-sizing:border-box;display:flex;flex-direction:row;align-items:center;gap:10px;width:100%;padding:0 12px;min-height:46px;cursor:pointer}
button:hover,button.sel{background:oklch(.94 .008 82)}
button:focus-visible{outline:2px solid oklch(.62 .15 70);outline-offset:-2px;background:oklch(.94 .008 82)}
@media(prefers-color-scheme:dark){button:hover,button:focus-visible,button.sel{background:oklch(.24 .014 74)}button:focus-visible{outline-color:oklch(.78 .15 80)}}
.srch{all:unset;box-sizing:border-box;display:block;width:calc(100% - 24px);height:30px;margin:8px 12px 4px;padding:0 10px 0 30px;border-radius:8px;border:1px solid oklch(.90 .008 82);background:oklch(.985 .004 85) url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='14' height='14' viewBox='0 0 24 24' fill='none' stroke='%23777' stroke-width='2' stroke-linecap='round'%3E%3Ccircle cx='11' cy='11' r='7'/%3E%3Cpath d='m20 20-3.5-3.5'/%3E%3C/svg%3E") no-repeat 10px center;font-size:13px;line-height:18px}
.srch::placeholder{color:oklch(.52 .01 78)}
.srch:focus{border-color:oklch(.82 .17 84);box-shadow:0 0 0 3px color-mix(in oklch,oklch(.82 .17 84) 30%,transparent)}
@media(prefers-color-scheme:dark){.srch{background-color:oklch(.20 .012 72);border-color:oklch(.30 .012 72)}}
.tx{display:flex;flex-direction:column;min-width:0}
.tx *{line-height:18px}
.tile{flex:none;width:28px;height:28px;border-radius:8px;background:oklch(.94 .008 82);color:oklch(.38 .01 72);display:grid;place-items:center;font-weight:600;font-size:12px}
@media(prefers-color-scheme:dark){.tile{background:oklch(.24 .014 74);color:oklch(.78 .008 82)}}
.s{color:oklch(.52 .01 78);font-size:12px;line-height:16px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.t{font-weight:500}
.ret{margin-left:auto;flex:none;width:22px;height:22px;border-radius:5px;border:1px solid oklch(.90 .008 82);background:oklch(.985 .004 85);display:none;place-items:center;color:oklch(.52 .01 78)}
button.sel .ret,button:hover .ret,button:focus-visible .ret{display:grid}
.hint{display:flex;gap:14px;height:32px;align-items:center;padding:0 12px;font-size:11px;color:oklch(.52 .01 78);border-top:1px solid oklch(.90 .008 82)}
.hint *{font-size:11px}
.hint kbd{font-family:'BB Inter',Inter,system-ui,sans-serif;background:oklch(.985 .004 85);border:1px solid oklch(.90 .008 82);border-radius:4px;padding:0 5px;margin-right:4px}
.lbl{padding:8px 12px 4px;font-size:11px;line-height:14px;font-weight:500;color:oklch(.52 .01 78)}
.muted{padding:10px 12px;color:oklch(.52 .01 78)}
.empty{display:flex;flex-direction:column;align-items:center;text-align:center;gap:4px;padding:12px}
.empty .ic{width:32px;height:32px;border-radius:10px;background:oklch(.94 .008 82);color:oklch(.52 .01 78);display:grid;place-items:center;margin-bottom:4px}
.empty .et{font-weight:600;line-height:18px}.empty .es{font-size:12px;line-height:16px;color:oklch(.52 .01 78)}
@media(prefers-color-scheme:dark){.empty .ic{background:oklch(.24 .014 74)}.hint kbd,.ret{background:oklch(.20 .012 72)}}
.gen{padding:12px;display:flex;flex-direction:column;gap:8px}
.gen .cap{font-size:11px;line-height:14px;color:oklch(.40 .01 72)}
.gen .pw{height:32px;border:1px solid oklch(.90 .008 82);border-radius:8px;padding:0 10px;display:flex;align-items:center;font-family:'BB Mono',ui-monospace,monospace;font-size:13px;overflow:hidden;white-space:nowrap}
.gen .meter{display:flex;gap:3px;align-items:center}.gen .meter i{flex:1;height:4px;border-radius:2px;background:oklch(.65 .15 150)}
.gen .meter b{font-size:11px;font-weight:500;color:oklch(.52 .01 78);margin-left:6px}
.gen button.primary{width:100%;min-height:32px;justify-content:center;border-radius:8px;background:oklch(.82 .17 84);color:oklch(.18 .01 70);font-weight:600}
.gen button.link{min-height:24px;width:auto;color:oklch(.52 .01 78);font-size:12px}
@media(prefers-color-scheme:dark){.gen .pw{border-color:oklch(.30 .012 72)}.gen .cap{color:oklch(.78 .008 82)}}
.row{display:flex;gap:8px;padding:8px 12px 12px;justify-content:flex-end}
.row button{width:auto;min-height:32px;justify-content:center;border:1px solid oklch(.90 .008 82);border-radius:8px;padding:0 12px}
.row button.primary,.lock button.primary{background:oklch(.82 .17 84);border-color:oklch(.82 .17 84);color:oklch(.18 .01 70);font-weight:600}
.row button.primary:focus-visible,.lock button.primary:focus-visible{background:oklch(.82 .17 84);outline:2px solid oklch(.62 .15 70);outline-offset:2px}
.row button:focus-visible{outline:2px solid oklch(.62 .15 70);outline-offset:2px}
@media(prefers-color-scheme:dark){.row button:focus-visible,.lock button.primary:focus-visible{outline-color:oklch(.78 .15 80)}}
.lock{display:flex;flex-direction:column;align-items:center;text-align:center;gap:4px;padding:16px 12px 12px}
.lock .ic{width:32px;height:32px;border-radius:10px;background:oklch(.94 .008 82);color:oklch(.52 .01 78);display:grid;place-items:center;margin-bottom:4px}
.lock .et{font-weight:600;line-height:18px}.lock .es{font-size:12px;line-height:16px;color:oklch(.52 .01 78)}
.lock button.primary{width:auto;min-height:32px;margin-top:8px;padding:0 16px;border-radius:8px;justify-content:center}
@media(prefers-color-scheme:dark){.lock .ic{background:oklch(.24 .014 74)}}
.of .ttl{padding:12px 12px 2px;font-size:15px;font-weight:600;line-height:20px}
.of .cap{padding:6px 12px 4px;font-size:10px;line-height:12px;text-transform:uppercase;letter-spacing:.06em;color:oklch(.52 .01 78)}
.of .it{display:flex;align-items:center;gap:10px;margin:0 12px;padding:8px;border:1px solid oklch(.90 .008 82);border-radius:8px}
.of .pwm{font-family:'BB Mono',ui-monospace,monospace;font-size:12px;color:oklch(.52 .01 78)}
.of .nv{min-height:24px;width:auto;margin:0 12px 10px;font-size:12px;color:oklch(.52 .01 78);text-decoration:underline}
@media(prefers-color-scheme:dark){.of .it{border-color:oklch(.30 .012 72)}}
.body{padding:10px 12px}
.pk{right:16px;top:16px;width:340px}
.pk .site{margin-left:auto;font-weight:500;color:oklch(.52 .01 78);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pk .ttl{padding:12px 12px 4px;font-size:15px;font-weight:600}
.pk .opt{border-top:1px solid oklch(.90 .008 82)}
.pk .opt[aria-pressed=true]{background:oklch(.94 .008 82);box-shadow:inset 3px 0 0 oklch(.82 .17 84)}
.pk .lbl{padding:0;font-size:11px;text-transform:uppercase;letter-spacing:.04em}
.pk .note{padding:0 12px 10px;font-size:12px;color:oklch(.52 .01 78)}
.pk .row{padding-top:4px}
@media(prefers-color-scheme:dark){.pk .opt{border-color:oklch(.30 .012 72)}.pk .opt[aria-pressed=true]{background:oklch(.24 .014 74)}}
button.all{border-top:1px solid oklch(.90 .008 82);font-size:12px;color:oklch(.40 .01 72);justify-content:center}
.foot{border-top:1px solid oklch(.90 .008 82)}.foot button{min-height:36px;font-size:12px;line-height:16px;color:oklch(.52 .01 78)}
@media(prefers-color-scheme:dark){.foot,.hd,.ret,.hint kbd{border-color:oklch(.30 .012 72)}.row button{border-color:oklch(.30 .012 72)}}
`
// @font-face does not apply inside a shadow root, so the bundled fonts are declared once on the page itself.
// They are extension files (web_accessible_resources); a page CSP that blocks them just falls back to system fonts.
function pageFonts() {
  if (document.getElementById('bb-pass-fonts')) return
  const u = (f: string) => chrome.runtime.getURL(`fonts/${f}.woff2`)
  const st = document.createElement('style')
  st.id = 'bb-pass-fonts'
  st.textContent = [[400, 'inter'], [500, 'inter'], [600, 'inter']].map(([w, n]) =>
    `@font-face{font-family:'BB Inter';font-weight:${w};font-display:swap;src:url(${u(`${n}-latin-${w}-normal`)}) format('woff2')}`).join('') +
    `@font-face{font-family:'BB Mono';font-weight:400;font-display:swap;src:url(${u('jetbrains-mono-latin-400-normal')}) format('woff2')}`
  try { (document.head ?? document.documentElement).append(st) } catch { /* no fonts, system fallback */ }
}
declare const BB_E2E: string | undefined
let host: HTMLElement | undefined
const HOST_STYLE: [string, string][] = [['all', 'initial'], ['display', 'block'], ['position', 'fixed'], ['inset', '0 auto auto 0'], ['width', '0'], ['height', '0'],
  ['overflow', 'visible'], ['opacity', '1'], ['visibility', 'visible'], ['pointer-events', 'auto'], ['transform', 'none'], ['filter', 'none'],
  ['clip-path', 'none'], ['mask', 'none'], ['mix-blend-mode', 'normal'], ['isolation', 'isolate'], ['background', 'transparent'], ['border', '0'], ['margin', '0'], ['padding', '0']]
let openedAt = 0
/** Page-controlled styling can hide or cover the host; act on a click only if it is opaque, old enough, and what the pointer hit. */
function safeClick(ev: Event): boolean {
  if (!ev.isTrusted || !host) return false
  const opacities: string[] = []
  const effects: { filter: string; clipPath: string }[] = []
  for (let n: Element | null = host; n; n = n.parentElement) {
    const cs = getComputedStyle(n)
    opacities.push(cs.opacity); effects.push({ filter: cs.filter, clipPath: cs.clipPath })
  }
  const m = ev as MouseEvent
  const hit = typeof m.clientX === 'number' && (m.clientX || m.clientY) ? document.elementFromPoint(m.clientX, m.clientY) === host : true
  return clickSafe(Date.now() - openedAt, opacities, hit, effects)
}
let root: ShadowRoot | undefined
function ui(): ShadowRoot {
  if (!root) {
    host = document.createElement('div')
    root = host.attachShadow({ mode: typeof BB_E2E === 'string' && BB_E2E ? 'open' : 'closed' })
    const st = document.createElement('style')
    st.textContent = CSS
    root.append(st)
    host.setAttribute('popover', 'manual')
    for (const [k, v] of HOST_STYLE) host.style.setProperty(k, v, 'important')
    document.documentElement.append(host)
    pageFonts()
  }
  try { (host as HTMLElement & { showPopover?: () => void }).showPopover?.() } catch { /* already open */ }
  return root
}
function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text = '', on?: (e: Event) => void) {
  const e = document.createElement(tag)
  if (cls) e.className = cls
  if (text) e.textContent = text
  if (on) e.addEventListener('click', (ev) => { if (safeClick(ev)) on(ev) })
  return e
}
function header() {
  const h = el('div', 'hd'); const w = el('span'); w.append('beebeeb', el('span', 'io', '.io')); h.append(typeof document.createElementNS === 'function' ? logoMark(16, AMBER) : el('span', 'dot', 'b'), w, el('span', 'p', 'Pass')); return h
}
function place(card: HTMLElement, anchor: HTMLElement, fresh = true) {
  if (fresh) openedAt = Date.now()
  const r = anchor.getBoundingClientRect()
  card.style.left = `${Math.max(8, Math.min(r.left, innerWidth - 328))}px`
  card.style.top = `${Math.min(r.bottom + 4, innerHeight - 60)}px`
}
let menuCard: HTMLElement | undefined
// The open menu card is tied to its field: one observer, a few listeners and a short href check, all set up when a card opens and removed when it closes.
let unwatchFn: (() => void) | undefined
function unwatchAnchor() { unwatchFn?.(); unwatchFn = undefined }
function watchAnchor(card: HTMLElement, input: HTMLInputElement) {
  unwatchAnchor()
  const href = location.href
  const check = () => {
    if (menuCard !== card) return unwatchAnchor()
    const r = input.getBoundingClientRect()
    const s = anchorState(input.isConnected, input.isConnected && visible(input), r, innerWidth, innerHeight)
    if (s === 'gone' || location.href !== href) closeMenu()
    else place(card, input, false)
  }
  const mo = new MutationObserver(check)
  mo.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['style', 'class', 'hidden', 'open', 'disabled'] })
  const timer = window.setInterval(check, 400) // pushState raises no event in this world; the address is compared here
  const evs = ['scroll', 'resize', 'popstate', 'hashchange']
  for (const e of evs) window.addEventListener(e, check, { capture: true, passive: true })
  unwatchFn = () => { mo.disconnect(); clearInterval(timer); for (const e of evs) window.removeEventListener(e, check, true) }
}
let menuApi: { focus: () => void; fill: () => void } | undefined
let dismissed = false
const closeMenu = (back = false) => {
  const had = !!menuCard
  unwatchAnchor()
  menuCard?.remove(); menuCard = undefined; menuApi = undefined
  if (had && back) { dismissed = true; try { menuFor?.focus() } catch { /* gone */ } }
}
const LOCK_IC = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/></svg>'
function lockedView(state: string) {
  const v = el('div', 'lock'); const ic = el('span', 'ic'); ic.innerHTML = LOCK_IC
  const locked = state === 'locked'
  v.append(ic, el('div', 'et', locked ? 'Pass is locked' : 'Sign in to Pass'), el('div', 'es', locked ? 'Unlock to find a login.' : 'Sign in to find a login.'),
    el('button', 'primary', locked ? 'Unlock' : 'Sign in', () => { void send({ t: 'openPopup' } as unknown as Msg); closeMenu() }))
  return v
}
let toastTimer: number | undefined
function toast(msg: string) {
  const c = el('div', 'card'); c.style.right = '16px'; c.style.bottom = '16px'
  c.append(el('div', 'body', msg)); ui().append(c)
  clearTimeout(toastTimer); toastTimer = window.setTimeout(() => c.remove(), 2500)
}

// ---- inline menu ----
let neverHere = false
const RET = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 5v7a3 3 0 0 1-3 3H5m0 0 4-4m-4 4 4 4"/></svg>'

/** BB_E2E builds only: how long the card took (from the pointer event to the card painted with its rows) and the fill (from the click on a row to the value in the field), as data attributes the speed measurement reads. */
const e2e = typeof BB_E2E === 'string' && !!BB_E2E
const sinceEvent = (t: number) => String(Math.round(Math.max(0, performance.now() - t)))
function markTiming(attr: 'shownMs' | 'filledMs', t: number, paint: boolean) {
  if (!e2e || !host) return
  const set = () => {
    if (!host) return
    host.dataset[attr] = sinceEvent(t)
    if (attr === 'filledMs') { host.dataset.clickedAt = String(Math.round(performance.timeOrigin + t)); host.dataset.filledAt = String(Date.now()) } // epoch ms: the proxy's request log is checked between the two
  }
  if (paint) requestAnimationFrame(() => requestAnimationFrame(set)) // the frame after the rows were put in
  else set()
}

async function openMenu(input: HTMLInputElement, role: Role, t0 = performance.now()) {
  closeMenu()
  if (host) { delete host.dataset.shownMs; delete host.dataset.filledMs }
  const card = el('div', 'card'); menuCard = card
  card.append(header())
  const body = el('div'); card.append(body)
  ui().append(card); place(card, input); watchAnchor(card, input)

  const addFoot = (never = true) => {
    if (!never) return
    const f = el('div', 'foot'); f.append(el('button', '', 'Never offer on this site', async () => {
      await send({ t: 'never', on: true }); neverHere = true; closeMenu()
      toast("Pass won't offer on this site. Change in Settings > Autofill.")
    })); card.append(f)
  }
  const fillFrom = async (it: { vaultId: string; id: string }, tc = performance.now()) => {
    const r = await send({ t: 'fill', vaultId: it.vaultId, id: it.id })
    closeMenu()
    if (r.ok && r.data) { fillLogin(input, r.data.username, r.data.password); markTiming('filledMs', tc, false); void copyCode(it) }
    else { if (e2e && host) host.dataset.fillError = String(r.error); toast(r.error === 'locked' ? 'Pass is locked' : 'Could not fill') }
  }

  if (role === 'new-password') {
    const view = el('div', 'gen'); body.append(view)
    const make = async () => {
      const r = await send({ t: 'generate' })
      if (menuCard !== card) return
      if (!r.ok || !r.password) { closeMenu(); return toast('Could not generate a password') }
      const pw = r.password
      view.replaceChildren(el('div', 'cap', 'Generated password'), el('div', 'pw', pw))
      const m = el('div', 'meter'); for (let i = 0; i < 4; i++) m.append(el('i')); m.append(el('b', '', 'Strong')); view.append(m)
      view.append(el('button', 'primary', 'Fill password', () => {
        closeMenu()
        for (const i of inputsIn(scopeOf(input))) if (roleOf(i) === 'new-password') setValue(i, pw)
        toast('Password filled. Beebeeb Pass will offer to save it.')
      }), el('button', 'link', 'Generate another', () => void make()))
    }
    await make()
    addFoot(); return
  }
  const r = await send({ t: 'list' })
  if (menuCard !== card) return
  if (r.never) { neverHere = true; closeMenu(); return }
  if ((r as { off?: boolean }).off) { closeMenu(); return }
  if (!r.ok) { body.append(el('div', 'muted', 'Beebeeb Pass is unavailable.')); return }
  if (r.state && r.state !== 'unlocked') {
    body.append(lockedView(r.state))
    addFoot(); return
  }
  // Only logins whose saved site matches this tab are ever offered here; picking another site's login happens in the popup.
  const SEARCH_IC = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>'
  const empty = (title: string, sub: string) => {
    const e = el('div', 'empty'); const ic = el('span', 'ic'); ic.innerHTML = SEARCH_IC
    e.append(ic, el('div', 'et', title), el('div', 'es', sub)); return e
  }
  const hint = el('div', 'hint')
  const setHint = (fill: boolean) => { hint.innerHTML = `${fill ? '<span><kbd>↵</kbd>Fill</span>' : ''}<span><kbd>Esc</kbd>Close</span>` }
  const showList = (all: MenuItem[], label: string) => {
    body.replaceChildren()
    if (!all.length) { body.append(empty('No logins for this site', 'Open Pass to pick another login.')); setHint(false); return }
    const search = document.createElement('input')
    search.type = 'search'; search.placeholder = 'Search Pass'; search.className = 'srch'; search.setAttribute('aria-label', 'Search logins')
    const list = el('div')
    let shown = all
    let sel = 0
    const mark = () => [...list.querySelectorAll('button')].forEach((b, n) => b.classList.toggle('sel', n === sel))
    const draw = () => {
      const q = search.value.trim().toLowerCase()
      shown = all.filter((it) => !q || `${it.title} ${it.sub}`.toLowerCase().includes(q))
      sel = 0
      list.replaceChildren(...(shown.length ? shown.map((it) => {
        const b = el('button', '', '', (ev) => void fillFrom(it, ev.timeStamp))
        const tx = el('span', 'tx'); tx.append(el('span', 't', it.title)); if (it.sub) tx.append(el('span', 's', it.sub))
        const ret = el('span', 'ret'); ret.innerHTML = RET
        b.append(el('span', 'tile', (it.title.trim()[0] ?? '?').toUpperCase()), tx, ret)
        return b
      }) : [empty('No match', 'Nothing matches what you typed.')]))
      mark(); setHint(shown.length > 0)
    }
    search.addEventListener('input', draw)
    search.addEventListener('keydown', (e) => {
      e.stopPropagation() // keeps the page's own key handlers from acting on these keys; the page can still observe them (it is not a secrecy boundary)
      if (e.key === 'Escape') closeMenu(true)
      else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); if (shown.length) { sel = (sel + (e.key === 'ArrowDown' ? 1 : shown.length - 1)) % shown.length; mark() } }
      else if (e.key === 'Enter' && safeClick(e) && shown[sel]) void fillFrom(shown[sel])
    })
    body.append(search, el('div', 'lbl', label), list)
    draw()
    menuApi = { focus: () => search.focus(), fill: () => { if (shown[sel]) void fillFrom(shown[sel]) } }
  }
  showList(r.items ?? [], 'Logins for this site')
  card.append(hint)
  addFoot()
  markTiming('shownMs', t0, true)
}

// ---- one-time codes ----
/** A code split over single-digit boxes goes one digit per box, starting at the focused one. */
function fillOtp(origin: HTMLInputElement, code: string) {
  if (origin.maxLength !== 1) return setValue(origin, code)
  const boxes = inputsIn(scopeOf(origin)).filter((i) => i.maxLength === 1 && visible(i))
  const at = Math.max(0, boxes.indexOf(origin))
  ;[...code].forEach((d, n) => boxes[at + n] && setValue(boxes[at + n], d))
}

async function openKindMenu(input: HTMLInputElement, kind: FillKind) {
  if (kind !== 'totp') return
  closeMenu()
  const card = el('div', 'card'); menuCard = card
  card.append(header())
  const body = el('div'); card.append(body)
  ui().append(card); place(card, input); watchAnchor(card, input)
  const r = await sendKind({ t: 'listKind', kind })
  if (menuCard !== card) return
  if (r.never) { neverHere = true; closeMenu(); return }
  if (r.off) { closeMenu(); return }
  if (!r.ok) { body.append(el('div', 'muted', 'Beebeeb Pass is unavailable.')); return }
  if (r.state && r.state !== 'unlocked') {
    body.append(lockedView(r.state)); return
  }
  const [label, none] = ['One-time codes for this site', 'No one-time code saved for this site.']
  if (!r.items?.length) { body.append(el('div', 'muted', none)); return }
  body.append(el('div', 'lbl', label))
  for (const it of r.items) {
    const b = el('button', '', '', async () => {
      const f = await sendKind({ t: 'fillKind', kind, vaultId: it.vaultId, id: it.id })
      closeMenu()
      if (!f.ok || !f.values) return toast(f.error === 'locked' ? 'Pass is locked' : 'Could not fill')
      fillOtp(input, f.values.otp ?? '')
    })
    const tx = el('span', 'tx'); tx.append(el('span', 't', it.title)); if (it.sub) tx.append(el('span', 's', it.sub))
    const ret = el('span', 'ret'); ret.innerHTML = RET
    b.append(el('span', 'tile', (it.title.trim()[0] ?? '?').toUpperCase()), tx, ret)
    body.append(b)
  }
}

/** After a login fill: if the login has a one-time code (and codes are on), the background copies the current one and clears it after 30 s. */
async function copyCode(it: { vaultId: string; id: string }) {
  try {
    await sendKind({ t: 'fillKind', kind: 'totp', vaultId: it.vaultId, id: it.id, copy: true } as KindMsg)
    // Copied, and cleared after 30 s, by the background (alarm + stored deadline); a page timer would die on submit navigation.
  } catch { /* no code */ }
}

// Tell the background when the user copies on this page, so it never wipes their copy after ours.
for (const ev of ['copy', 'cut']) document.addEventListener(ev, (e) => { if (e.isTrusted) void chrome.runtime.sendMessage({ t: 'userCopy', at: Date.now() }).catch(() => undefined) }, true)

const fillAction = (role: Role): { kind: FillKind } | undefined => (role === 'otp' ? { kind: 'totp' } : undefined)

function fillLogin(origin: HTMLInputElement, username: string, password: string) {
  const fields = inputsIn(scopeOf(origin)).filter((i) => roleOf(i) === 'username' || roleOf(i) === 'password')
  const pw = fields.find((i) => roleOf(i) === 'password')
  const user = fields.filter((i) => roleOf(i) === 'username' && (!pw || (i.compareDocumentPosition(pw) & Node.DOCUMENT_POSITION_FOLLOWING))).pop()
  if (user && username) setValue(user, username)
  if (pw && password) setValue(pw, password)
  // Two-step logins: only the username is on screen; the password page opens its own menu.
  if (!pw && !user) setValue(origin, username || password)
}

// Fill data pushed by the background after the user picked a login in the popup / vault tab and confirmed the site.
// Only the extension itself can reach this (a page cannot send runtime messages); the origin must still be the one confirmed.
chrome.runtime.onMessage.addListener((m: FillPickMsg, sender, reply) => {
  if (sender.id !== chrome.runtime.id || sender.tab || !m || m.t !== 'fillpick') return false
  if (m.origin !== location.origin) { reply({ ok: false, error: 'The tab changed. Pick again.' }); return false }
  const all = [...document.querySelectorAll('input')].filter((i) => !!roleOf(i))
  const active = document.activeElement
  const target = (active instanceof HTMLInputElement && ['username', 'password'].includes(roleOf(active) ?? '') ? active : undefined)
    ?? all.find((i) => roleOf(i) === 'password') ?? all.find((i) => roleOf(i) === 'username')
  if (!target) { reply({ ok: false, error: 'No sign-in form on that tab.' }); return false }
  fillLogin(target, m.username, m.password)
  reply({ ok: true })
  return false
})

// Only a real pointer press or key release on the field opens the menu; a scripted focus() / click() never does.
const onGesture = (e: Event) => {
  const t = e.target
  if (!opensMenu(e.type, e.isTrusted) || neverHere || !(t instanceof HTMLInputElement)) return
  if (e.type === 'pointerdown') dismissed = false
  if (e.type === 'keyup') {
    const k = (e as KeyboardEvent).key
    if (['Escape', 'Enter', 'Shift'].includes(k)) return
    if (k !== 'Tab' && k !== 'ArrowDown' && (dismissed || t.value)) return
  }
  if (menuCard && menuFor === t) return
  menuFor = t
  const role = roleOf(t)
  const act = fillAction(role)
  if (act) return void openKindMenu(t, act.kind)
  if (role === 'otp' || !role) return closeMenu()
  const kind = formKind(inputsIn(scopeOf(t)).map(roleOf))
  // A bare text field is only a login field when the form has a password or the page says it is a username.
  if (role === 'username' && kind === 'none' && !/username/.test(t.autocomplete)) return closeMenu()
  void openMenu(t, role, e.timeStamp)
}
let menuFor: HTMLInputElement | undefined
document.addEventListener('pointerdown', onGesture, true)
document.addEventListener('keyup', onGesture, true)
document.addEventListener('mousedown', (e) => { if (menuCard && e.target !== host && e.target !== menuFor) { closeMenu(); dismissed = true } }, true)
let offerDismiss: (() => void) | undefined
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    if (menuCard) closeMenu(e.target === host || document.activeElement === host)
    if (offerDismiss) offerDismiss()
  } else if (menuApi && menuFor && e.target === menuFor && e.isTrusted && e.key === 'ArrowDown') {
    // Only ArrowDown moves into the menu; Enter in the page field submits the page's own form.
    e.preventDefault(); e.stopPropagation(); menuApi.focus()
  }
}, true)

// ---- save / update prompt ----
let lastSubmit = 0
function captureCard(inputs: HTMLInputElement[]): boolean {
  const by = (r: FillRole) => inputs.find((i) => i.value && fillRoleOf(i) === r)
  const num = by('cc-number')
  if (!num) return false
  const exp = by('cc-exp')?.value ?? (by('cc-exp-month') && by('cc-exp-year') ? `${by('cc-exp-month')!.value}/${by('cc-exp-year')!.value}` : '')
  lastSubmit = Date.now()
  void sendKind({ t: 'submittedCard', number: num.value, name: by('cc-name')?.value ?? '', exp, csc: by('cc-csc')?.value ?? '' }).then((r) => {
    if (r.offer) showCardOffer(r.offer.title)
    else setTimeout(() => void checkPending(), 1500)
  })
  return true
}
function capture(scope: ParentNode) {
  if (neverHere || Date.now() - lastSubmit < 1000) return
  const inputs = inputsIn(scope)
  if (captureCard(inputs)) return
  const pwEl = pickNewPassword(inputs.filter((i) => i.value && (roleOf(i) === 'new-password' || roleOf(i) === 'password')))
  const filled = (list: HTMLInputElement[]) => list.filter((i) => i.value.trim() && roleOf(i) === 'username')
  if (!pwEl) {
    // Step 1 of a two-step page: no password yet; hand the broker the user name for the password step.
    const u = filled(inputs).pop()
    if (u) { lastSubmit = Date.now(); void send({ t: 'submitted', username: u.value.trim(), password: '' }) }
    return
  }
  // The user name: the nearest field before the password, else one after it (email asked below the password), else the
  // page's own email field when the form is only part of the page.
  const before = filled(inputs).filter((i) => i.compareDocumentPosition(pwEl) & Node.DOCUMENT_POSITION_FOLLOWING).pop()
  const user = before ?? filled(inputs)[0] ?? (scope === document ? undefined : filled(inputsIn(document))[0])
  lastSubmit = Date.now()
  void send({ t: 'submitted', username: user?.value.trim() ?? '', password: pwEl.value }).then((r) => {
    if (r.offer) showOffer(r.offer)
    // Page navigated away? The next page asks for the pending offer on load. SPA: ask again shortly.
    else setTimeout(() => void checkPending(), 1500)
  })
}
document.addEventListener('submit', (e) => { if (e.isTrusted && e.target instanceof HTMLFormElement) capture(e.target) }, true)
document.addEventListener('click', (e) => {
  const b = (e.target as Element | null)?.closest?.('button, input[type=submit], [role=button]')
  if (b && e.isTrusted) capture(b.closest('form') ?? document)
}, true)
document.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.isTrusted && e.target instanceof HTMLInputElement && e.target.type === 'password') capture(scopeOf(e.target))
}, true)

function showOffer(o: NonNullable<Reply['offer']>) {
  closeMenu()
  const card = el('div', 'card'); card.style.right = '16px'; card.style.top = '16px'
  card.append(header())
  const who = o.username ? ` for ${o.username}` : ''
  if (o.kind === 'addurl') {
    card.append(el('div', 'body', `Add ${o.host} to “${o.title}”?`))
    const row = el('div', 'row')
    row.append(
      el('button', '', 'No', async () => { await send({ t: 'dismiss' }); card.remove() }),
      el('button', 'primary', 'Add', async () => {
        const r = await send({ t: 'save' }); card.remove()
        toast(r.ok ? `Added ${o.host} to “${o.title}”` : r.error?.includes('changed on another') ? 'That item changed on another device. Not saved.' : 'Could not save')
      }))
    card.append(row); ui().append(card)
    return
  }
  card.classList.add('of')
  const user = o.username ?? ''
  const site = o.kind === 'new' ? o.host : o.title
  card.append(el('div', 'ttl', o.kind === 'new' ? 'Save login?' : 'Update password?'), el('div', 'cap', o.kind === 'new' ? 'New login' : 'Saved login'))
  const it = el('div', 'it'); const tx = el('span', 'tx'); tx.append(el('span', 't', site || o.host))
  tx.append(el('span', 's', user ? user : o.host)); const pwm = el('span', 'pwm', '••••••••'); pwm.style.marginLeft = 'auto'
  it.append(el('span', 'tile', (((site || o.host) ?? '?')[0] ?? '?').toUpperCase()), tx, pwm); card.append(it)
  card.append(el('div', 'body', o.kind === 'new' ? `Save this login${who} to Beebeeb Pass?` : `Update the password${user ? ` for ${user}` : ''} in “${o.title}”?`))
  const row = el('div', 'row')
  const done = () => { card.remove(); offerDismiss = undefined }
  offerDismiss = () => { void send({ t: 'dismiss' }); done() }
  row.append(
    el('button', '', 'Not now', async () => { await send({ t: 'dismiss' }); done() }),
    el('button', 'primary', o.kind === 'new' ? 'Save' : 'Update', async () => {
      const r = await send({ t: 'save' }); done(); toast(r.ok ? 'Saved to Beebeeb Pass' : 'Could not save')
    }))
  card.append(row)
  card.append(el('button', 'nv', 'Never for this site', async () => { await send({ t: 'never', on: true }); neverHere = true; done() }))
  ui().append(card)
}
function showCardOffer(title: string) {
  closeMenu()
  const card = el('div', 'card'); card.style.right = '16px'; card.style.top = '16px'
  card.append(header(), el('div', 'body', `Save “${title}” to Beebeeb Pass?`))
  const row = el('div', 'row')
  const gone = () => { card.remove(); offerDismiss = undefined }
  offerDismiss = () => { void send({ t: 'dismiss' }); gone() }
  row.append(
    el('button', '', 'Not now', async () => { await send({ t: 'dismiss' }); gone() }),
    el('button', 'primary', 'Save', async () => { const r = await sendKind({ t: 'saveCard' }); gone(); toast(r.ok ? 'Saved to Beebeeb Pass' : 'Could not save') }))
  card.append(row); ui().append(card)
}
async function checkPending() {
  const c = await sendKind({ t: 'pendingCard' })
  if (c.offer) return showCardOffer(c.offer.title)
  const r = await send({ t: 'pending' })
  if (r.never) neverHere = true
  else if (r.offer) showOffer(r.offer)
}
void checkPending()
// Passkeys: the MAIN-world hook (passkeys-main.js) asks through window.postMessage; this answers over a port to the worker.
startPasskeyBridge({ ui, el: el as never, header })
