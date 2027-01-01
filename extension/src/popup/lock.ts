import { plainError } from '../../../ui/src/pass/core.ts'
import { t } from '../../../ui/src/i18n.ts'
import type { DesktopStatus, LockInfo } from '../../../ui/src/pass.ts'
import { bioAsking, bioWith, isLinux, isWindows } from '../platform.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, app, h, show, markBad, openVaultTab, svgEl } from './common.ts'
import { authForm, icon, adoptCss, lockStyles, lockBar, lkField, stayLine, banner, sessionEndedScreen, offline, OFFLINE_TEXT, FINGERPRINT } from './auth.ts'
import { render, signOutAsked } from './router.ts'

const CSS = `
.tid { position: relative; width: 168px; height: 168px; margin: 79px auto 0; padding: 0; min-height: 0; border: 0; border-radius: 50%; flex: none; color: var(--amber);
  background: color-mix(in oklch, var(--amber) 9%, transparent); box-shadow: inset 0 0 0 1px color-mix(in oklch, var(--amber) 8%, transparent); display: grid; place-items: center; }
.tid::before { content: ''; position: absolute; width: 140px; height: 140px; border-radius: 50%; background: radial-gradient(circle at 50% 35%, oklch(0.24 0.012 70), oklch(0.17 0.008 70)); box-shadow: inset 0 0 0 1px color-mix(in oklch, var(--amber) 22%, transparent), inset 0 1px 0 oklch(1 0 0 / .06); }
.tid > svg { position: relative; }
.tid:hover::before { background: radial-gradient(circle at 50% 35%, oklch(0.27 0.014 70), oklch(0.19 0.01 70)); }
.tid i { position: absolute; border-radius: 50%; border: 1px solid color-mix(in oklch, var(--amber) 35%, transparent); opacity: 0; }
.tid.on i { animation: tid-pulse 1.8s ease-out infinite; }
.tid.on i:nth-child(2) { animation-delay: .6s; } .tid.on i:nth-child(3) { animation-delay: 1.2s; }
@keyframes tid-pulse { from { inset: 14px; opacity: .8; } to { inset: -34px; opacity: 0; } }
.tid.on { background: transparent; box-shadow: none; }
.tid.on::before { box-shadow: inset 0 0 0 1px color-mix(in oklch, var(--amber) 55%, transparent); }
.lk-touch h1 { margin-top: 22px; font-size: 24px; line-height: 30px; }
.lk-touch .lk-sub { margin-top: 6px; }
.lk-touch .lk-alt { margin-top: 29px; } .lk-touch .lk-or { margin-top: 15px; text-align: center; font-size: 13px; color: var(--ink-3); }
.lk-pin-dots { display: flex; justify-content: center; gap: 14px; margin-top: 22px; height: 12px; }
.lk-pin-dots i { width: 12px; height: 12px; border-radius: 50%; box-sizing: border-box; border: 1.5px solid var(--ink-4, var(--ink-3)); }
.lk-pin-dots i.f { background: var(--amber); border-color: var(--amber); }
.lk-keys { display: grid; grid-template-columns: repeat(3, 100px); grid-auto-rows: 62px; gap: 10px; justify-content: center; margin-top: 32px; }
.lk-keys button { height: 62px; width: 100px; min-height: 0; padding: 0; border: 0; border-radius: 14px; font-size: 24px; font-weight: 400; color: var(--ink); background: var(--card); box-shadow: inset 0 0 0 1px var(--hairline), var(--cp-sh), 0 1px 2px oklch(0 0 0 / .3); }
.lk-keys button:hover { background: var(--sel); } .lk-keys button:active { background: var(--cp-bg); }
.lk-keys button.q { background: none; box-shadow: none; color: var(--ink-3); }
.lk-keys button[disabled] { opacity: .5; }
.lk-pin { outline: none; }
.lk-pw-alts { display: flex; justify-content: center; gap: 14px; margin-top: 14px; }
`

/** Once per open: the popup is a fresh page each time it opens, so a module flag is "this open". A cancel sets it too. */
let asked = false
export const resetAsked = (): void => { asked = false }
export const wasAsked = (): boolean => asked
/** The lock came by itself in a window that stands open: nobody may be there, so the desktop app is asked only after a click, or when the
 *  window comes to the front. */
let quiet = false
let onFront: (() => void) | undefined
export function lockedByItself(on: boolean): void { quiet = on; onFront = undefined; if (on) asked = false }
export function cameToFront(): void { const run = onFront; quiet = false; onFront = undefined; run?.() }
/** Tries left after the last wrong PIN in this open. The server also refuses the PIN when this browser was signed out somewhere else,
 *  so only a refusal right after "1 attempt left" is the third wrong try. */
let lastLeft: number | undefined

export type DesktopState = DesktopStatus & { inWindow?: boolean }
/** The popup asks the desktop for Touch ID / Hello by itself only when the link is paired, the app answers, its own window is not what asks,
 *  nothing was asked yet this open and the session is alive. */
export function wantsAutoAsk(st: DesktopState | undefined, info: Pick<LockInfo, 'sessionEnded'>, spent: boolean): boolean {
  return !spent && !info.sessionEnded && !st?.inWindow && usable(st)
}
/** Paired and the app is there to answer (what the Touch ID / Hello button needs). */
export const usable = (st: DesktopStatus | undefined): boolean => !!st?.host && st.paired && (st.app === 'open' || st.app === 'locked')
/** How a failed desktop request reads: a refusal or cancel is the person's own choice, nothing to say. */
export function desktopFail(e: unknown): 'cancelled' | 'app_closed' | 'own_session_unopened' | 'in_window' | 'failed' {
  const m = String((e as Error)?.message ?? e)
  return /refus|cancel|denied|declin/i.test(m) ? 'cancelled' : m === 'app_closed' ? 'app_closed' : m === 'own_session_unopened' ? 'own_session_unopened' : m === 'in_window' ? 'in_window' : 'failed'
}

async function desktopState(): Promise<DesktopState | undefined> {
  if (!pass.desktopStatus || !pass.unlockWithDesktop) return undefined
  const st = await pass.desktopStatus().catch(() => undefined) as DesktopState | undefined
  return usable(st) ? st : undefined
}

const fingerprint = (size: number): Node => {
  if (typeof document.createElementNS !== 'function') return h('span')
  if (isLinux()) return icon('key', size)
  const s = svgEl('svg', { width: String(size), height: String(size), viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.5', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' })
  for (const d of FINGERPRINT) s.append(svgEl('path', { d }))
  return s
}
const link = (text: string, on: () => void) => h('button', { class: 'link', type: 'button', onclick: on }, text)
const openPass = () => h('button', { class: 'lk-alt', type: 'button', onclick: () => openVaultTab() }, icon('lock', 16), 'Open Pass')
const signOutLink = () => link('Use another account', () => void signOutAsked())

type View = 'touch' | 'pin' | 'password'
/** Locked: Touch ID / Hello first (via Pass desktop), PIN second, password last. A passkey cannot be asked from the popup, so it opens the vault tab. */
export async function unlockScreen(want: boolean | View = false, note?: string): Promise<void> {
  lockStyles(); adoptCss(CSS)
  if (await pass.needsPhrase()) {
    // A browser signed in with another device has no sealed key: once its session is gone the password signs it in again, the master key cannot.
    return (await pass.state().catch(() => '')) === 'signed-out' ? sessionEndedScreen(note) : phraseScreen()
  }
  const stP = desktopState()
  const [info, email] = await Promise.all([
    pass.lockInfo().catch((): LockInfo => ({ pin: false, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false })),
    pass.email().catch(() => ''),
  ])
  if (info.sessionEnded) return sessionEndedScreen(note)
  const first: View = info.pin ? 'pin' : 'password'
  const wanted: View = want === true ? 'password' : want === false ? first : want
  const initial: View = wanted === 'pin' && !info.pin ? 'password' : wanted === 'touch' ? first : wanted
  const go = (v: View, n?: string): void => { quiet = false; void unlockScreen(v, n) }
  const cutLine = info.cutImport ? 'lockscreen.cutImport' : info.cut ? 'lockscreen.cut' : info.cutExport ? 'lockscreen.cutExport' : ''
  let shown: Element | null = null
  const draw = (v: View, withTouch: boolean, st?: DesktopState) => {
    if (v === 'touch' && st) touchView(info, email, go, st)
    else if (v === 'pin' && info.pin) pinView(info, withTouch, go, email)
    else passwordView(info, email, withTouch, go, note)
    if (cutLine) document.querySelector('.lk .lk-foot')?.before(h('p', { class: 'lk-sub', style: 'margin-top: 12px' }, t(cutLine)))
    shown = app.firstElementChild
  }
  draw(initial, false)
  void stP.then((st) => {
    if (!st || want === true) return
    if (app.firstElementChild !== shown) return // the person moved on to another screen
    const input = document.querySelector('.screen input') as HTMLInputElement | null
    if (input && input.value) return // already typing a password
    if (document.querySelector('.lk-pin-dots i.f')) return // already typing a PIN
    if (wanted === 'touch' || want === false) draw('touch', false, st)
    else draw(initial, true, st)
  })
}

function touchView(info: LockInfo, email: string, go: (v: View, n?: string) => void, st?: DesktopState) {
  const what = bioWith()
  const label = st?.inWindow ? 'Unlock with the desktop app' : 'Unlock with ' + what
  const disc = h('button', { class: 'tid', type: 'button', title: label, 'aria-label': label }, h('i', {}), h('i', {}), h('i', {}), fingerprint(52))
  const title = h('h1', {}, label)
  const sub = h('p', { class: 'lk-sub', role: 'status' }, email)
  let poll: ReturnType<typeof setInterval> | undefined
  const stopPoll = () => { if (poll) clearInterval(poll); poll = undefined }
  const watch = () => {
    if (poll) return
    poll = setInterval(() => {
      if (disc.isConnected === false) return stopPoll()
      void pass.state().then((s) => { if (s === 'unlocked') { stopPoll(); void render() } }).catch(() => undefined)
    }, 1000)
  }
  const ask = async () => {
    asked = true; quiet = false; onFront = undefined
    disc.classList.add('on'); disc.setAttribute('disabled', '')
    title.textContent = bioAsking()
    sub.className = 'lk-sub'; sub.textContent = isLinux() ? 'Confirm in Beebeeb Pass on this computer.' : what + ' is asking for your ' + (isWindows() ? 'face, fingerprint or PIN.' : 'fingerprint.')
    try { await pass.unlockWithDesktop!(); stopPoll(); await render() } catch (e) {
      disc.classList.remove('on'); disc.removeAttribute('disabled')
      const f = desktopFail(e)
      if (f === 'in_window') {
        title.textContent = 'Unlock Beebeeb Pass on this computer'
        sub.className = 'lk-sub'; sub.textContent = 'Its window is open now. This one opens by itself after that.'
        watch()
        return
      }
      title.textContent = label
      sub.className = f === 'cancelled' ? 'lk-sub' : 'lk-sub bad'
      sub.textContent = f === 'cancelled' ? email : f === 'app_closed' ? t('lockscreen.desktopClosed') : f === 'own_session_unopened' ? t('lockscreen.desktopSignIn') : t('lockscreen.desktopFailed')
    }
  }
  disc.addEventListener('click', () => void ask())
  const foot = h('div', { class: 'lk-foot' })
  show(h('div', { class: 'lk lk-touch' }, lockBar(), disc, title, sub,
    h('button', { class: 'lk-alt', type: 'button', onclick: () => go(info.pin ? 'pin' : 'password') }, info.pin ? 'Use PIN' : 'Use password'),
    ...(info.pin ? [h('p', { class: 'lk-or' }, 'or ', link('use your password', () => go('password')))] : []),
    ...(info.passkey ? [h('div', { style: 'margin-top: 10px' }, openPass())] : []),
    foot))
  void stayLine().then((p) => foot.replaceChildren(p))
  void desktopState().then((now) => {
    const auto = () => { if (disc.isConnected !== false && wantsAutoAsk(now, info, asked)) void ask() }
    if (quiet) onFront = auto; else auto()
  })
}

function pinView(info: LockInfo, withTouch: boolean, go: (v: View, n?: string) => void, email = '') {
  let pin = ''
  let busy = false
  const sub = h('p', { class: 'lk-sub', role: 'status' }, asked ? (isLinux() ? 'The desktop app' : bioWith()) + ' did not work. Try your 6-digit PIN.' : 'Enter your 6-digit PIN.')
  const dots = h('div', { class: 'lk-pin-dots', 'aria-hidden': 'true' }, ...Array.from({ length: 6 }, () => h('i', {})))
  const paint = () => Array.from(dots.children).forEach((d, i) => (d as HTMLElement).className = i < pin.length ? 'f' : '')
  const submit = async () => {
    busy = true
    try { await pass.unlockWithPin(pin); lastLeft = undefined; await render() } catch (e) {
      const m = (e as Error).message
      if (m === 'pin_gone') {
        const third = lastLeft === 1; lastLeft = undefined
        return go('password', third ? t('lockscreen.pinGoneTitle') + '. ' + t('lockscreen.pinGoneBody') : undefined)
      }
      if (m === 'session_ended') return void unlockScreen()
      const left = (e as Error & { attemptsLeft?: number }).attemptsLeft // the limit and its words are core's (3): nothing is counted here
      if (left !== undefined) lastLeft = left
      sub.className = 'lk-sub bad'
      sub.textContent = m === 'pin_wrong' ? t('lockscreen.pinWrong') + (typeof left === 'number' ? '. ' + (left === 1 ? t('lockscreen.pinLeft1') : t('lockscreen.pinLeft', { n: left })) : '') : plainError(m)
      pin = ''; paint(); busy = false
    }
  }
  const press = (d: string) => { if (busy || pin.length >= 6) return; pin += d; paint(); if (pin.length === 6) void submit() }
  const back = () => { if (busy) return; pin = pin.slice(0, -1); paint() }
  const key = (label: string, on: () => void, cls = '') => h('button', { type: 'button', class: cls, onclick: on }, label)
  const del = h('button', { type: 'button', class: 'q', title: 'Delete', 'aria-label': 'Delete', onclick: back }, icon('back', 20))
  const fp = withTouch
    ? h('button', { type: 'button', class: 'q', title: 'Use ' + bioWith(), 'aria-label': 'Use ' + bioWith(), onclick: () => go('touch') }, fingerprint(20))
    : h('span', {})
  const keys = h('div', { class: 'lk-keys' }, ...'123456789'.split('').map((d) => key(d, () => press(d))), fp, key('0', () => press('0')), del)
  const root = h('div', { class: 'lk lk-pin', tabindex: '-1' }, lockBar(),
    h('h1', { style: 'margin-top: 32px' }, 'Enter your PIN'), ...(email ? [h('p', { class: 'lk-sub lk-email' }, email)] : []), sub, dots, keys,
    ...(info.passkey ? [h('div', { style: 'margin: 14px 12px 0' }, openPass())] : []),
    h('div', { class: 'lk-foot' }, link('Use your password', () => go('password'))))
  root.addEventListener('keydown', (ev) => {
    const k = (ev as KeyboardEvent).key
    if (/^\d$/.test(k)) press(k); else if (k === 'Backspace') back()
  })
  show(root); root.focus()
}

function passwordView(info: LockInfo, email: string, withTouch: boolean, go: (v: View, n?: string) => void, note?: string) {
  const sub = withTouch ? isLinux() ? 'Needed when the desktop app is closed.' : 'Needed when ' + bioWith() + ' is off.' : t('lockscreen.sub')
  const alts = [
    ...(withTouch ? [link('Use ' + bioWith(), () => go('touch'))] : []),
    ...(info.pin ? [link('Use PIN', () => go('pin'))] : []),
  ]
  const stay = h('div', {})
  show(h('div', { class: 'lk' }, lockBar(),
    h('h1', { style: 'margin-top: 44px' }, 'Enter your password'), h('p', { class: 'lk-sub', style: 'margin-bottom: 22px' }, sub),
    ...(note ? [h('div', { style: 'margin-bottom: 10px' }, banner('shield', note))] : []),
    authForm('unlock', email), stay,
    ...(alts.length ? [h('div', { class: 'lk-pw-alts' }, ...alts)] : []),
    ...(info.passkey ? [h('div', { style: 'margin-top: 14px' }, openPass())] : []),
    h('div', { class: 'lk-foot' }, link('Forgot password?', () => openVaultTab('#forgot')), signOutLink())))
  void stayLine(true).then((p) => { (p as HTMLElement).style.marginTop = '17px'; stay.replaceChildren(p) })
}

/** First unlock on this device: signing in proves the password, but only the master key opens the vaults. */
export function phraseScreen() {
  lockStyles()
  const err = h('div', { hidden: '' })
  const phrase = h('textarea', { rows: '3', autocomplete: 'off', spellcheck: 'false', autofocus: '', 'aria-label': 'Master key (12 words)' })
  const pw = h('input', { type: 'password', autocomplete: 'current-password' })
  // The worker holds the password typed at sign-in; the field appears only when it no longer does (password_needed).
  const go = h('button', { class: 'lk-go', type: 'submit' }, 'Unlock')
  const phraseBox = lkField('Master key (12 words)', phrase, 'key'); phraseBox.classList.add('tall')
  const form = h('form', { class: 'lk-form' }, phraseBox, err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      await pass.unlockWithPhrase(phrase.value, pw.value)
      await render()
    } catch (e) {
      if ((e as Error).message === 'password_needed' || /password_needed/.test(String((e as Error).message))) {
        if (!pw.isConnected) phraseBox.after(lkField('Account password', pw, 'lock', true))
        err.replaceChildren(banner('info', 'Enter your password too, so this device can seal the key.'))
        err.removeAttribute('hidden')
        go.removeAttribute('disabled')
        pw.focus()
        return
      }
      if (/not[_ ]signed[_ ]in/i.test((e as Error).message)) return sessionEndedScreen() // the sign-in went with the idle worker: only the password brings it back
      const lost = offline((e as Error).message) // says nothing about the words
      err.replaceChildren(lost ? banner('info', OFFLINE_TEXT) : banner('shield', plainError((e as Error).message)))
      err.removeAttribute('hidden')
      if (lost) { markBad(phrase, false); phraseBox.removeAttribute('aria-invalid') }
      else { markBad(phrase); phraseBox.setAttribute('aria-invalid', 'true') }
      go.removeAttribute('disabled')
    }
  })
  show(h('div', { class: 'lk' }, lockBar(false), h('h1', { style: 'margin-top: 30px' }, 'Unlock this device'),
    h('p', { class: 'lk-sub', style: 'margin-bottom: 25px' }, 'Enter your master key (12 words) once. It is sealed on this device, so later you only need your password.'),
    form, h('div', { class: 'lk-links' }, link('Cancel', () => void signOutAsked()))))
}

/** The locked screen. */
export async function screen(_root: HTMLElement, _v: PopupView): Promise<void> {
  return unlockScreen()
}
