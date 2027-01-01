// Content script (top frame only): detects login / sign-up fields, places the in-page card, fills on a trusted click, and
// offers to save or update after a submit. A page can observe and script its own DOM, so no card is drawn in it: every card
// lives in the extension-owned iframe (inpage.html, src/inpage/), which the page can read nothing in and sees no key typed in.
// This file keeps the field detection, the trusted-gesture gate (an isTrusted pointer or key only), the placement and the
// card's lifetime (it follows its field and closes with it). Cards and identities are never offered here.
import { logoMark } from '../../ui/src/logo.ts'
import { autoUnlockFor } from './inpage/kit.ts'
import { CONFIRM_MARK, classify, formKind } from '../../ui/src/detect.ts'
import { plain, USER } from '../../ui/src/field-words.ts'
import type { FieldInfo, Role } from '../../ui/src/detect.ts'
import { classifyFill, clickSafe, fillableBox, opensMenu, pickNewPassword } from './detect.ts'
import type { FillKind, FillRole, KindMsg, KindReply } from './detect.ts'
import { anchorState } from './card-anchor.ts'
import { startPasskeyBridge } from './passkeys-content.ts'
import { startOtp } from './inpage/otp.ts'
import { deepActive, inputsIn, lookInside, parentOf, scopeOf, seesShadow, targetOf } from './dom-scope.ts'
import type { FillPickMsg, FrameCard, FrameEvent, Msg, Reply } from './messages.ts'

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
  return inputsIn(scopeOf(el)).some((i) => {
    if (i === el || i.type === 'hidden' || !visible(i)) return false
    const t = plain(`${i.name} ${i.id} ${i.autocomplete}`)
    return isPassword(i) || USER.test(t) || /user|login|e-?mail|account|identifier/.test(t)
  })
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
  for (let n: Element | null = el; n; n = parentOf(n)) chain.push(getComputedStyle(n))
  return fillableBox(r.width, r.height, chain)
}
/** Password fields seen hidden, with what the page calls them: the same input under another name asks for something else. */
const seenHidden = new WeakMap<HTMLInputElement, string>()
/** Name and id, or for an input with neither its placeholder; '' when there is nothing to know it by. */
const nameId = (el: HTMLInputElement) => (el.name || el.id ? `${el.name} ${el.id}` : el.placeholder.trim())
const noteHidden = (el: HTMLInputElement) => { if (el.type === 'password') seenHidden.set(el, nameId(el)) }
/** A password field, hidden or made readable with the page's eye (whatever language or words are on it). */
const isPassword = (el: HTMLInputElement) => el.type === 'password' ||
  el.type === 'text' && (nameId(el) !== '' || /(current|new)-password/i.test(el.autocomplete)) && seenHidden.get(el) === nameId(el) && !/(^|\s)(username|email)(\s|$)/i.test(el.autocomplete)
document.addEventListener('input', (e) => { const t = targetOf(e); if (t instanceof HTMLInputElement) noteHidden(t) }, true)
/** A hidden field marked for a one-time code asks for something typed now: no login, no generated password, nothing to save.
 *  Our own web vault marks the field that confirms the account password so, and with CONFIRM_MARK, which stays when its eye
 *  makes the text readable. */
const typedNow = (el: HTMLInputElement) => el.hasAttribute(CONFIRM_MARK) || isPassword(el) && /(^|\s)one-time-code(\s|$)/i.test(el.autocomplete)
const roleOf = (el: Element): Role => {
  if (!(el instanceof HTMLInputElement)) return null
  noteHidden(el)
  if (el.disabled || el.readOnly || typedNow(el) || !visible(el)) return null
  return classify(isPassword(el) ? { ...info(el), type: 'password' } : info(el))
}
const fillRoleOf = (el: Element): FillRole | null => (el instanceof HTMLInputElement && !el.disabled && !el.readOnly && visible(el) ? classifyFill(info(el)) : null)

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
.hd .io{color:oklch(.82 .17 84);font-weight:600}.hd .p{font-family:'BB Mono',ui-monospace,monospace;font-size:10px;letter-spacing:.06em;text-transform:uppercase}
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
.gen button.primary{width:100%;min-height:32px;justify-content:center;border-radius:10px;background:oklch(.82 .17 84);color:oklch(.22 .01 70);font-weight:600}
.gen button.link{min-height:24px;width:auto;color:oklch(.52 .01 78);font-size:12px}
@media(prefers-color-scheme:dark){.gen .pw{border-color:oklch(.30 .012 72)}.gen .cap{color:oklch(.78 .008 82)}}
.row{display:flex;gap:8px;padding:8px 12px 12px;justify-content:flex-end}
.row button{width:auto;min-height:32px;justify-content:center;border:1px solid oklch(.90 .008 82);border-radius:10px;padding:0 12px}
.row button.primary,.lock button.primary{background:oklch(.82 .17 84);border-color:oklch(.82 .17 84);color:oklch(.22 .01 70);font-weight:600}
.row button.primary:hover,.lock button.primary:hover,.gen button.primary:hover{background:oklch(.78 .165 84);border-color:oklch(.78 .165 84)}
.row button.primary:focus-visible,.lock button.primary:focus-visible{background:oklch(.82 .17 84);outline:2px solid oklch(.62 .15 70);outline-offset:2px}
.row button:focus-visible{outline:2px solid oklch(.62 .15 70);outline-offset:2px}
@media(prefers-color-scheme:dark){.row button:focus-visible,.lock button.primary:focus-visible{outline-color:oklch(.78 .15 80)}}
.lock{display:flex;flex-direction:column;align-items:center;text-align:center;gap:4px;padding:16px 12px 12px}
.lock .ic{width:32px;height:32px;border-radius:10px;background:oklch(.94 .008 82);color:oklch(.52 .01 78);display:grid;place-items:center;margin-bottom:4px}
.lock .et{font-weight:600;line-height:18px}.lock .es{font-size:12px;line-height:16px;color:oklch(.52 .01 78)}
.lock button.primary{width:auto;min-height:32px;margin-top:8px;padding:0 16px;border-radius:10px;justify-content:center}
@media(prefers-color-scheme:dark){.lock .ic{background:oklch(.24 .014 74)}}
.of .ttl{padding:12px 12px 2px;font-size:15px;font-weight:600;line-height:20px}
.of .cap{padding:6px 12px 4px;font-size:10px;line-height:12px;text-transform:uppercase;letter-spacing:.06em;color:oklch(.52 .01 78)}
.of .it{display:flex;align-items:center;gap:10px;margin:0 12px;padding:8px;border:1px solid oklch(.90 .008 82);border-radius:8px}
.of .pwm{font-family:'BB Mono',ui-monospace,monospace;font-size:12px;color:oklch(.52 .01 78)}
.of .nv{min-height:24px;width:auto;margin:0 12px 10px;font-size:12px;color:oklch(.52 .01 78);text-decoration:underline}
@media(prefers-color-scheme:dark){.of .it{border-color:oklch(.30 .012 72)}}
.body{padding:10px 12px}
.pk{right:16px;top:16px;width:340px}
.pk .hd{padding:0 16px}
.pk .site{margin-left:auto;font-weight:500;color:oklch(.52 .01 78);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pk .ttl{padding:14px 16px 10px;font-size:15px;font-weight:600}
.pk .opt{padding:9px 16px;border-top:1px solid oklch(.90 .008 82)}
.pk .opt[aria-pressed=true]{background:oklch(.94 .008 82);box-shadow:inset 3px 0 0 oklch(.82 .17 84)}
.pk .lbl{padding:0;font-size:11px;text-transform:uppercase;letter-spacing:.04em}
.pk .note{padding:0 16px 12px;font-size:12px;color:oklch(.52 .01 78)}
.pk .row{padding:12px 16px}
@media(prefers-color-scheme:dark){.pk .opt{border-color:oklch(.30 .012 72)}.pk .opt[aria-pressed=true]{background:oklch(.24 .014 74)}}
button.all{border-top:1px solid oklch(.90 .008 82);font-size:12px;color:oklch(.40 .01 72);justify-content:center}
.foot{border-top:1px solid oklch(.90 .008 82)}.foot button{min-height:36px;font-size:12px;line-height:16px;color:oklch(.52 .01 78)}
@media(prefers-color-scheme:dark){.foot,.hd,.ret,.hint kbd{border-color:oklch(.30 .012 72)}.row button{border-color:oklch(.30 .012 72)}}
@media(prefers-color-scheme:dark){.hd .p,.s,.hint,.lbl,.muted,.empty .es,.lock .es,.gen .meter b,.gen button.link,.of .cap,.of .pwm,.of .nv,.pk .site,.pk .note,.foot button{color:oklch(.62 .006 78)}}
`
// @font-face does not apply inside a shadow root, so the bundled fonts are declared once on the page itself.
// They are extension files (web_accessible_resources); a page CSP that blocks them just falls back to system fonts.
// (Only the passkey prompts and the short toasts still draw here: they hold no vault data.)
let fontsLoaded = false
function pageFonts() {
  if (fontsLoaded) return
  // Loaded from bytes with the FontFace API: no extension address is written into the page (a style rule would hand the page the base URL of inpage.html).
  fontsLoaded = true
  const faces: [string, string, string][] = [['BB Inter', '400', 'inter-latin-400-normal'], ['BB Inter', '500', 'inter-latin-500-normal'], ['BB Inter', '600', 'inter-latin-600-normal'], ['BB Mono', '400', 'jetbrains-mono-latin-400-normal']]
  for (const [family, weight, file] of faces) {
    void fetch(chrome.runtime.getURL(`fonts/${file}.woff2`)).then((r) => r.arrayBuffer()).then(async (buf) => {
      const ff = new FontFace(family, buf, { weight }); await ff.load(); document.fonts.add(ff)
    }).catch(() => { /* a page CSP can block it: system fonts */ })
  }
}
declare const BB_E2E: string | undefined
let host: HTMLElement | undefined
const HOST_STYLE: [string, string][] = [['all', 'initial'], ['display', 'block'], ['position', 'fixed'], ['inset', '0 auto auto 0'], ['width', '0'], ['height', '0'],
  ['overflow', 'visible'], ['opacity', '1'], ['visibility', 'visible'], ['pointer-events', 'auto'], ['transform', 'none'], ['filter', 'none'],
  ['clip-path', 'none'], ['mask', 'none'], ['mix-blend-mode', 'normal'], ['isolation', 'isolate'], ['background', 'transparent'], ['border', '0'], ['margin', '0'], ['padding', '0']]
let openedAt = 0
/** The host's own opacity, filter and clip chain, as page-controlled styling can hide or cover it. */
function hostChain() {
  const opacities: string[] = []
  const effects: { filter: string; clipPath: string }[] = []
  for (let n: Element | null = host ?? null; n; n = parentOf(n)) {
    const cs = getComputedStyle(n)
    opacities.push(cs.opacity); effects.push({ filter: cs.filter, clipPath: cs.clipPath })
  }
  return { opacities, effects }
}
/** Page-controlled styling can hide or cover the host; act on a click only if it is opaque, old enough, and what the pointer hit. */
function safeClick(ev: Event): boolean {
  if (!ev.isTrusted || !host) return false
  const { opacities, effects } = hostChain()
  const m = ev as MouseEvent
  const hit = typeof m.clientX === 'number' && (m.clientX || m.clientY) ? document.elementFromPoint(m.clientX, m.clientY) === host : true
  return clickSafe(Date.now() - openedAt, opacities, hit, effects)
}
/** The same checks for a pick made in the frame (the click itself happened in the extension's document): the host is opaque, old enough, and not covered where the card is. */
function safeFrame(): boolean {
  if (!host || !frame) return false
  const r = frame.getBoundingClientRect()
  const x = Math.max(0, Math.min(innerWidth - 1, r.left + r.width / 2)), y = Math.max(0, Math.min(innerHeight - 1, r.top + 30))
  const { opacities, effects } = hostChain()
  return clickSafe(Date.now() - openedAt, opacities, document.elementFromPoint(x, y) === host, effects)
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

// ---- the in-page frame ----
const PAD = 12 // the card's margin inside the frame (room for its shadow); the iframe sits PAD outside where the card should be
/** The card widths the frames draw: suggestions and locked 340 (31, 12), 2FA 270 (32), save and update 310 (33, 34). */
const cardW = (c: FrameCard): number => (c === 'otp' ? 270 : c === 'save' || c === 'update' ? 310 : 340)
let frame: HTMLIFrameElement | undefined
let promptOpen = false
let openAtMs = 0 // epoch ms of the pointer event that opened the card (the speed measurement's start)
let unlockSpent = false // the once-per-page auto Touch ID: set when it was asked for, never set again after
function place(card: HTMLElement, anchor: HTMLElement, fresh = true, w = 340) {
  if (fresh) openedAt = Date.now()
  const r = anchor.getBoundingClientRect()
  card.style.left = `${Math.max(8, Math.min(r.left, innerWidth - (w - 12))) - PAD}px`
  card.style.top = `${Math.min(r.bottom + 4, innerHeight - 60) - PAD}px`
}
let menuCard: HTMLElement | undefined // the open frame
// The open card is tied to its field: one observer, a few listeners and a short href check, all set up when a card opens and removed when it closes.
let unwatchFn: (() => void) | undefined
function unwatchAnchor() { unwatchFn?.(); unwatchFn = undefined }
function watchAnchor(card: HTMLElement, input: HTMLInputElement, w = 340) {
  unwatchAnchor()
  const href = location.href
  const check = () => {
    if (menuCard !== card) return unwatchAnchor()
    const r = input.getBoundingClientRect()
    const s = anchorState(input.isConnected, input.isConnected && visible(input), r, innerWidth, innerHeight)
    if (s === 'gone' || location.href !== href) closeMenu()
    else place(card, input, false, w)
  }
  const mo = new MutationObserver(check)
  mo.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['style', 'class', 'hidden', 'open', 'disabled'] })
  const timer = window.setInterval(check, 400) // pushState raises no event in this world; the address is compared here
  const evs = ['scroll', 'resize', 'popstate', 'hashchange']
  for (const e of evs) window.addEventListener(e, check, { capture: true, passive: true })
  unwatchFn = () => { mo.disconnect(); clearInterval(timer); for (const e of evs) window.removeEventListener(e, check, true) }
}
let dismissed = false
/** A card the frame asked to hold open (a save was not made): a press elsewhere does not close it; Escape, the cross and another card still do. */
let held = false
const closeMenu = (back = false) => {
  const had = !!menuCard
  unwatchAnchor()
  frame?.remove(); frame = undefined; menuCard = undefined; promptOpen = false; held = false
  if (had && back) { dismissed = true; try { menuFor?.focus() } catch { /* gone */ } }
}
let toastTimer: number | undefined
function toast(msg: string, ms = 2500) {
  const c = el('div', 'card'); c.style.right = '16px'; c.style.bottom = '16px'
  c.append(el('div', 'body', msg)); ui().append(c)
  clearTimeout(toastTimer); toastTimer = window.setTimeout(() => c.remove(), ms)
}

/** Opens the frame (iframe of inpage.html, extension origin) at the field, or top right for a prompt. What to show is the worker's to say: the frame asks it. */
function openFrame(card: FrameCard, gesture: 'click' | 'focus' | 'none', role: Role, input?: HTMLInputElement, t0 = performance.now()) {
  closeMenu()
  if (host) { delete host.dataset.shownMs; delete host.dataset.filledMs }
  const autoUnlock = !!input && autoUnlockFor(gesture, role, unlockSpent)
  if (autoUnlock) unlockSpent = true
  const f = document.createElement('iframe')
  f.title = 'Beebeeb Pass'
  const token = crypto.randomUUID() + crypto.randomUUID() // one use, per open; only this iframe's address (inside the closed shadow root) carries it
  f.src = chrome.runtime.getURL('inpage.html') + '#' + token
  for (const [k, v] of [['position', 'fixed'], ['z-index', '2147483647'], ['border', '0'], ['margin', '0'], ['padding', '0'], ['width', `${cardW(card) + 2 * PAD}px`], ['max-width', 'none'], ['height', '0'],
    ['color-scheme', 'light dark'], ['background', 'transparent'], ['opacity', '1'], ['filter', 'none'], ['clip-path', 'none']]) f.style.setProperty(k, v, 'important')
  frame = f; menuCard = f; promptOpen = card === 'save' || card === 'update'
  openAtMs = Math.round(performance.timeOrigin + t0)
  ui().append(f)
  if (input) { place(f, input, true, cardW(card)); watchAnchor(f, input, cardW(card)) } else { openedAt = Date.now(); f.style.setProperty('right', `${16 - PAD}px`, 'important'); f.style.setProperty('top', `${16 - PAD}px`, 'important') }
  if (autoUnlock && input) {
    // The card's PIN field takes the cursor by itself; somebody who is already typing in the page keeps it (once).
    const field = input, was = field.value, until = Date.now() + 3000
    const back = (e: FocusEvent) => {
      const from = e.composedPath()[0]
      if (menuCard !== f || Date.now() > until) return document.removeEventListener('focusout', back, true)
      if (!(from instanceof HTMLInputElement) || (from === field && field.value === was)) return
      document.removeEventListener('focusout', back, true)
      setTimeout(() => { if (menuCard === f && deepActive() === host) from.focus() }, 0)
    }
    document.addEventListener('focusout', back, true)
  }
  void send({ t: 'frameOpen', open: { card, role, gesture, autoUnlock, t0: openAtMs }, token })
}
const openPrompt = (card: 'save' | 'update') => openFrame(card, 'none', null)

/** BB_E2E builds only: how long the card took (from the pointer event to the card painted with its rows) and the fill (from the click on a row to the value in the field), as data attributes the speed measurement reads. */
const e2e = typeof BB_E2E === 'string' && !!BB_E2E
function markTiming(attr: 'shownMs' | 'filledMs', startEpoch: number, paint: boolean) {
  if (!e2e || !host) return
  const set = () => {
    if (!host) return
    host.dataset[attr] = String(Math.round(Math.max(0, Date.now() - startEpoch)))
    if (attr === 'filledMs') { host.dataset.clickedAt = String(Math.round(startEpoch)); host.dataset.filledAt = String(Date.now()) } // epoch ms: the proxy's request log is checked between the two
  }
  if (paint) requestAnimationFrame(() => requestAnimationFrame(set)) // the frame after the rows were put in
  else set()
}

/** What the frame says (the worker relays it; a page cannot send runtime messages). A pick only counts if the host is still opaque, old enough and uncovered. */
function onFrameEvent(ev: FrameEvent) {
  switch (ev.t) {
    case 'size': if (frame) frame.style.setProperty('height', `${Math.min(ev.h, innerHeight - 8)}px`, 'important'); break
    case 'shown': if (frame) markTiming('shownMs', openAtMs, true); break
    case 'close': closeMenu(!!ev.back); break
    case 'never': neverHere = true; closeMenu(); break
    case 'hold': held = true; break
    case 'toast': toast(ev.msg); break
    case 'unlockTried': unlockSpent = true; break
    case 'fillFailed':
      if (e2e && host) host.dataset.fillError = String(ev.error)
      closeMenu(); toast(ev.error === 'locked' ? 'Pass is locked' : 'Could not fill'); break
    case 'fill': {
      const input = menuFor
      if (!menuCard || promptOpen || !input || !safeFrame()) return
      closeMenu(); fillLogin(input, ev.username, ev.password); markTiming('filledMs', ev.at ?? Date.now(), false); break
    }
    case 'otp': {
      const input = menuFor
      if (!menuCard || promptOpen || !input || !safeFrame()) return
      closeMenu(); fillOtp(input, ev.code); break
    }
    case 'fillPassword': {
      const input = menuFor
      if (!menuCard || promptOpen || !input || !safeFrame()) return
      closeMenu()
      for (const i of inputsIn(scopeOf(input))) if (roleOf(i) === 'new-password') setValue(i, ev.password)
      toast(ev.unsaved ? 'Password filled. It is not saved in Pass.' : 'Password filled. Beebeeb Pass will offer to save it.', ev.unsaved ? 8000 : undefined); break
    }
  }
}

let neverHere = false
/** A code split over single-digit boxes goes one digit per box, starting at the focused one. */
function fillOtp(origin: HTMLInputElement, code: string) {
  if (origin.maxLength !== 1) return setValue(origin, code)
  const boxes = inputsIn(scopeOf(origin)).filter((i) => i.maxLength === 1 && visible(i))
  const at = Math.max(0, boxes.indexOf(origin))
  ;[...code].forEach((d, n) => boxes[at + n] && setValue(boxes[at + n], d))
}

// Tell the background when the user copies on this page, so it never wipes their copy after ours.
for (const ev of ['copy', 'cut']) document.addEventListener(ev, (e) => { if (e.isTrusted) void chrome.runtime.sendMessage({ t: 'userCopy', at: Date.now() }).catch(() => undefined) }, true)

const fillAction = (role: Role): { kind: FillKind } | undefined => (role === 'otp' ? { kind: 'totp' } : undefined)

function fillLogin(origin: HTMLInputElement, username: string, password: string) {
  const all = inputsIn(scopeOf(origin)); if (!all.includes(origin)) all.push(origin)
  const roles = new Map(all.map((i) => [i, roleOf(i)]))
  const fields = all.filter((i) => roles.get(i) === 'username' || roles.get(i) === 'password')
  const pi = fields.findIndex((i) => roles.get(i) === 'password'), pw = pi < 0 ? undefined : fields[pi]
  // The last user-name field before the password, in the order of the page: compareDocumentPosition says nothing
  // across shadow roots (a component per field), the order of inputsIn does.
  const user = fields.filter((i, n) => roles.get(i) === 'username' && (pi < 0 || n < pi)).pop()
  if (user && username) setValue(user, username)
  if (pw && password) setValue(pw, password)
  // Two-step logins: only the username is on screen; the password page opens its own menu.
  if (!pw && !user) setValue(origin, isPassword(origin) ? password : username || password)
}


// Fill data pushed by the background after the user picked a login in the popup / vault tab and confirmed the site, and what the in-page frame says.
// Only the extension itself can reach this (a page cannot send runtime messages); the origin must still be the one confirmed.
chrome.runtime.onMessage.addListener((m: FillPickMsg | { t: 'frameEvent'; ev: FrameEvent }, sender, reply) => {
  if (sender.id !== chrome.runtime.id || sender.tab || !m) return false
  if (m.t === 'frameEvent') { onFrameEvent(m.ev); return false }
  if (m.t !== 'fillpick') return false
  if (m.origin !== location.origin) { reply({ ok: false, error: 'The tab changed. Pick again.' }); return false }
  let all = inputsIn(document).filter((i) => !!roleOf(i))
  const active = deepActive()
  if (!all.some((i) => roleOf(i) === 'password') || (active instanceof HTMLInputElement && !all.includes(active))) {
    lookInside()
    all = inputsIn(document).filter((i) => !!roleOf(i))
  }
  const target = (active instanceof HTMLInputElement && ['username', 'password'].includes(roleOf(active) ?? '') ? active : undefined)
    ?? all.find((i) => roleOf(i) === 'password') ?? all.find((i) => roleOf(i) === 'username')
  if (!target) { reply({ ok: false, error: 'No sign-in form on that tab.' }); return false }
  fillLogin(target, m.username, m.password)
  reply({ ok: true })
  return false
})

// Only a real pointer press or key release on the field opens the card; a scripted focus() / click() never does.
const onGesture = (e: Event) => {
  const t = targetOf(e)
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
  const gesture = e.type === 'pointerdown' ? 'click' : 'focus'
  const act = fillAction(role)
  if (act) return void openFrame('otp', gesture, role, t, e.timeStamp)
  if (role === 'otp' || !role) { if (!held) closeMenu(); return }
  const kind = formKind(inputsIn(scopeOf(t)).map(roleOf))
  // A bare text field is only a login field when the form has a password or the page says it is a username.
  if (role === 'username' && kind === 'none' && !/username/.test(t.autocomplete)) { if (!held) closeMenu(); return }
  openFrame('suggest', gesture, role, t, e.timeStamp)
}
let menuFor: HTMLInputElement | undefined
document.addEventListener('pointerdown', onGesture, true)
document.addEventListener('keyup', onGesture, true)
document.addEventListener('mousedown', (e) => { const t = targetOf(e); if (menuCard && !held && t !== host && t !== menuFor) { closeMenu(); dismissed = true } }, true)
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    if (promptOpen) { void send({ t: 'dismiss' }); closeMenu() } // a prompt: the same as "Not now"
    else if (menuCard) closeMenu(deepActive() === host)
  } else if (menuCard && !promptOpen && menuFor && targetOf(e) === menuFor && e.isTrusted && e.key === 'ArrowDown') {
    // Only ArrowDown moves into the card; Enter in the page field submits the page's own form.
    e.preventDefault(); e.stopPropagation(); frame?.focus()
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
    if (r.offer) openPrompt('save')
    else setTimeout(() => void checkPending(), 1500)
  })
  return true
}
function capture(scope: ParentNode) {
  if (neverHere || Date.now() - lastSubmit < 1000) return
  const inputs = inputsIn(scope).filter((i) => i.value)
  if (!inputs.length) return
  const role = new Map(inputs.map((i) => [i, roleOf(i)]))
  const roleOfIn = (i: HTMLInputElement) => (role.has(i) ? role.get(i) : roleOf(i))
  if (captureCard(inputs)) return
  const pwEl = pickNewPassword(inputs.filter((i) => i.value && (roleOfIn(i) === 'new-password' || roleOfIn(i) === 'password')))
  const filled = (list: HTMLInputElement[]) => list.filter((i) => i.value.trim() && roleOfIn(i) === 'username')
  if (!pwEl) {
    // Step 1 of a two-step page: no password yet; hand the broker the user name for the password step.
    const u = filled(inputs).pop()
    if (u) { lastSubmit = Date.now(); void send({ t: 'submitted', username: u.value.trim(), password: '' }) }
    return
  }
  // The user name: the nearest field before the password, else one after it (email asked below the password), else the
  // page's own email field when the form is only part of the page.
  // A field before it in the order of the page; the order stands where the two files have different roots.
  const pi = inputs.indexOf(pwEl)
  const before = filled(inputs).filter((i) => { const at = inputs.indexOf(i); return at >= 0 ? at < pi : !!(i.compareDocumentPosition(pwEl) & Node.DOCUMENT_POSITION_FOLLOWING) }).pop()
  const user = before ?? filled(inputs)[0] ?? (scope === document ? undefined : filled(inputsIn(document))[0])
  lastSubmit = Date.now()
  void send({ t: 'submitted', username: user?.value.trim() ?? '', password: pwEl.value }).then((r) => {
    if (r.offer) openPrompt(r.offer.kind === 'new' || r.offer.kind === 'refused' ? 'save' : 'update')
    // Page navigated away? The next page asks for the pending offer on load. SPA: ask again shortly.
    else setTimeout(() => void checkPending(), 1500)
  })
}
document.addEventListener('submit', (e) => { const t = targetOf(e); if (e.isTrusted && t instanceof HTMLFormElement) capture(t) }, true)
document.addEventListener('click', (e) => {
  if (!e.isTrusted) return
  targetOf(e) // notes a component
  const b = e.composedPath().find((n): n is HTMLElement => n instanceof HTMLElement && n.matches('button, input[type=submit], [role=button]'))
  if (b) capture(scopeOf(b))
}, true)
document.addEventListener('keydown', (e) => {
  const t = targetOf(e)
  if (e.key === 'Enter' && e.isTrusted && t instanceof HTMLInputElement && isPassword(t)) capture(scopeOf(t))
}, true)


async function checkPending() {
  const c = await sendKind({ t: 'pendingCard' })
  if (c.offer) return openPrompt('save')
  const r = await send({ t: 'pending' })
  if (r.never) neverHere = true
  else if (r.offer) openPrompt(r.offer.kind === 'new' || r.offer.kind === 'refused' ? 'save' : 'update')
}
void checkPending()
/** A page has fields to look at: an input, or a component the person already touched (before that nothing looks inside one). */
function hasFieldOnPage(): boolean {
  return seesShadow() || !!document.querySelector('input')
}
// The 2FA card (29): offered by itself, top right, when a one-time-code field is on the page.
startOtp({ any: () => !neverHere && hasFieldOnPage(), find: () => (neverHere ? undefined : inputsIn(document).find((i) => roleOf(i) === 'otp')), shown: () => !!menuCard, open: (i) => { menuFor = i; openFrame('otp', 'none', 'otp') }, close: () => closeMenu() })
// Passkeys: the MAIN-world hook (passkeys-main.js) asks through window.postMessage; this answers over a port to the worker.
startPasskeyBridge({ ui, el: el as never, header })
