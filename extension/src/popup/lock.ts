import { plainError } from '../../../ui/src/pass/core.ts'
import { t } from '../../../ui/src/i18n.ts'
import type { DesktopStatus, LockInfo } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, show, markBad, openVaultTab, svgEl } from './common.ts'
import { authForm, icon, adoptCss, lockStyles, lockBar, lkField, stayLine, banner, sessionEndedScreen, FINGERPRINT } from './auth.ts'
import { render } from './router.ts'

const CSS = `
.tid { position: relative; width: 168px; height: 168px; margin: 79px auto 0; padding: 0; min-height: 0; border: 0; border-radius: 50%; flex: none; color: var(--jewel);
  background: color-mix(in oklch, var(--jewel) 9%, transparent); box-shadow: inset 0 0 0 1px color-mix(in oklch, var(--jewel) 8%, transparent); display: grid; place-items: center; }
.tid::before { content: ''; position: absolute; width: 140px; height: 140px; border-radius: 50%; background: radial-gradient(circle at 50% 35%, oklch(0.24 0.012 70), oklch(0.17 0.008 70)); box-shadow: inset 0 0 0 1px color-mix(in oklch, var(--jewel) 22%, transparent), inset 0 1px 0 oklch(1 0 0 / .06); }
.tid > svg { position: relative; }
.tid:hover::before { background: radial-gradient(circle at 50% 35%, oklch(0.27 0.014 70), oklch(0.19 0.01 70)); }
.tid i { position: absolute; border-radius: 50%; border: 1px solid color-mix(in oklch, var(--jewel) 35%, transparent); opacity: 0; }
.tid.on i { animation: tid-pulse 1.8s ease-out infinite; }
.tid.on i:nth-child(2) { animation-delay: .6s; } .tid.on i:nth-child(3) { animation-delay: 1.2s; }
@keyframes tid-pulse { from { inset: 14px; opacity: .8; } to { inset: -34px; opacity: 0; } }
.tid.on { background: transparent; box-shadow: none; }
.tid.on::before { box-shadow: inset 0 0 0 1px color-mix(in oklch, var(--jewel) 55%, transparent); }
.lk-touch h1 { margin-top: 22px; font-size: 24px; line-height: 30px; }
.lk-touch .lk-sub { margin-top: 6px; }
.lk-touch .lk-alt { margin-top: 29px; } .lk-touch .lk-or { margin-top: 15px; text-align: center; font-size: 13px; color: var(--ink-3); }
.lk-pin-dots { display: flex; justify-content: center; gap: 14px; margin-top: 22px; height: 12px; }
.lk-pin-dots i { width: 12px; height: 12px; border-radius: 50%; box-sizing: border-box; border: 1.5px solid var(--ink-4, var(--ink-3)); }
.lk-pin-dots i.f { background: var(--jewel); border-color: var(--jewel); box-shadow: 0 0 8px color-mix(in oklch, var(--jewel) 50%, transparent); }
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

/** The popup asks the desktop for Touch ID / Hello by itself only when the link is paired, the app answers, nothing was asked yet this open and the session is alive. */
export function wantsAutoAsk(st: DesktopStatus | undefined, info: Pick<LockInfo, 'sessionEnded'>, spent: boolean): boolean {
  return !spent && !info.sessionEnded && usable(st)
}
/** Paired and the app is there to answer (what the Touch ID / Hello button needs). */
export const usable = (st: DesktopStatus | undefined): boolean => !!st?.host && st.paired && (st.app === 'open' || st.app === 'locked')
/** How a failed desktop request reads: a refusal or cancel is the person's own choice, nothing to say. */
export function desktopFail(e: unknown): 'cancelled' | 'app_closed' | 'own_session_unopened' | 'failed' {
  const m = String((e as Error)?.message ?? e)
  return /refus|cancel|denied|declin/i.test(m) ? 'cancelled' : m === 'app_closed' ? 'app_closed' : m === 'own_session_unopened' ? 'own_session_unopened' : 'failed'
}

async function desktopState(): Promise<DesktopStatus | undefined> {
  if (!pass.desktopStatus || !pass.unlockWithDesktop) return undefined
  const st = await pass.desktopStatus().catch(() => undefined)
  return usable(st) ? st : undefined
}

const fingerprint = (size: number): Node => {
  if (typeof document.createElementNS !== 'function') return h('span')
  const s = svgEl('svg', { width: String(size), height: String(size), viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.5', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' })
  for (const d of FINGERPRINT) s.append(svgEl('path', { d }))
  return s
}
const nowPlatform = () => (/win/i.test((globalThis.navigator as Navigator | undefined)?.platform ?? '') ? 'Windows Hello' : 'Touch ID')
const link = (text: string, on: () => void) => h('button', { class: 'link', type: 'button', onclick: on }, text)
const openPass = () => h('button', { class: 'lk-alt', type: 'button', onclick: () => openVaultTab() }, icon('lock', 16), 'Open Pass')
const signOutLink = () => link('Use another account', async () => { await pass.signOut(); await render() })

type View = 'touch' | 'pin' | 'password'
/** Locked: Touch ID / Hello first (via Pass desktop), PIN second, password last. A passkey cannot be asked from the popup, so it opens the vault tab. */
export async function unlockScreen(want: boolean | View = false, note?: string): Promise<void> {
  lockStyles(); adoptCss(CSS)
  if (await pass.needsPhrase()) return phraseScreen()
  const info = await pass.lockInfo().catch((): LockInfo => ({ pin: false, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false }))
  if (info.sessionEnded) return sessionEndedScreen()
  const st = await desktopState()
  const first: View = st ? 'touch' : info.pin ? 'pin' : 'password'
  const view: View = want === true ? 'password' : want === false ? first : want
  const email = await pass.email().catch(() => '')
  const go = (v: View, n?: string) => void unlockScreen(v, n)
  if (view === 'touch' && st) return touchView(info, email, go)
  if (view === 'pin' && info.pin) return pinView(info, !!st, go, email)
  return passwordView(info, email, !!st, go, note)
}

function touchView(info: LockInfo, email: string, go: (v: View, n?: string) => void) {
  const what = nowPlatform()
  const disc = h('button', { class: 'tid', type: 'button', title: 'Unlock with ' + what, 'aria-label': 'Unlock with ' + what }, h('i', {}), h('i', {}), h('i', {}), fingerprint(52))
  const title = h('h1', {}, 'Unlock with ' + what)
  const sub = h('p', { class: 'lk-sub', role: 'status' }, email)
  const ask = async () => {
    asked = true
    disc.classList.add('on'); disc.setAttribute('disabled', '')
    title.textContent = what === 'Touch ID' ? 'Touch the sensor…' : 'Verify with Windows Hello…'
    sub.className = 'lk-sub'; sub.textContent = what + ' is asking for your ' + (what === 'Touch ID' ? 'fingerprint.' : 'face, fingerprint or PIN.')
    try { await pass.unlockWithDesktop!(); await render() } catch (e) {
      disc.classList.remove('on'); disc.removeAttribute('disabled')
      title.textContent = 'Unlock with ' + what
      const f = desktopFail(e)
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
  void desktopState().then((now) => { if (wantsAutoAsk(now, info, asked)) void ask() })
}

function pinView(info: LockInfo, withTouch: boolean, go: (v: View, n?: string) => void, email = '') {
  let pin = ''
  let busy = false
  const sub = h('p', { class: 'lk-sub', role: 'status' }, asked ? nowPlatform() + ' did not work. Try your 6-digit PIN.' : 'Enter your 6-digit PIN.')
  const dots = h('div', { class: 'lk-pin-dots', 'aria-hidden': 'true' }, ...Array.from({ length: 6 }, () => h('i', {})))
  const paint = () => Array.from(dots.children).forEach((d, i) => (d as HTMLElement).className = i < pin.length ? 'f' : '')
  const submit = async () => {
    busy = true
    try { await pass.unlockWithPin(pin); await render() } catch (e) {
      const m = (e as Error).message
      if (m === 'pin_gone') return go('password', t('lockscreen.pinGoneTitle') + '. ' + t('lockscreen.pinGoneBody'))
      if (m === 'session_ended') return void unlockScreen()
      const left = (e as Error & { attemptsLeft?: number }).attemptsLeft // the limit and its words are core's (3): nothing is counted here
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
    ? h('button', { type: 'button', class: 'q', title: 'Use ' + nowPlatform(), 'aria-label': 'Use ' + nowPlatform(), onclick: () => go('touch') }, fingerprint(20))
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
  const other = withTouch || info.pin
  const sub = other ? 'Needed after too many wrong PINs, or when ' + nowPlatform() + ' is off.' : t('lockscreen.sub')
  const alts = [
    ...(withTouch ? [link('Use ' + nowPlatform(), () => go('touch'))] : []),
    ...(info.pin ? [link('Use PIN', () => go('pin'))] : []),
  ]
  const stay = h('div', {})
  show(h('div', { class: 'lk' }, lockBar(),
    h('h1', { style: 'margin-top: 44px' }, 'Enter your password'), h('p', { class: 'lk-sub', style: 'margin-bottom: 22px' }, sub),
    ...(note ? [h('div', { style: 'margin-bottom: 10px' }, banner('shield', note))] : []),
    authForm('unlock', email), stay,
    ...(alts.length ? [h('div', { class: 'lk-pw-alts' }, ...alts)] : []),
    ...(info.passkey ? [h('div', { style: 'margin-top: 14px' }, openPass())] : []),
    h('div', { class: 'lk-foot' }, link('Forgot password? Use your recovery key', () => phraseScreen(() => void unlockScreen(true))), signOutLink())))
  void stayLine(true).then((p) => { (p as HTMLElement).style.marginTop = '17px'; stay.replaceChildren(p) })
}

/** First unlock on this device: signing in proves the password, but only the master key opens the vaults. Also the way in when the password is forgotten. */
export function phraseScreen(back?: () => void) {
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
      err.replaceChildren(banner('shield', plainError((e as Error).message)))
      err.removeAttribute('hidden')
      markBad(phrase); phraseBox.setAttribute('aria-invalid', 'true')
      go.removeAttribute('disabled')
    }
  })
  show(h('div', { class: 'lk' }, lockBar(false), h('h1', { style: 'margin-top: 30px' }, 'Unlock this device'),
    h('p', { class: 'lk-sub', style: 'margin-bottom: 25px' }, 'Enter your master key (12 words) once. It is sealed on this device, so later you only need your password.'),
    form, h('div', { class: 'lk-links' }, link(back ? 'Back' : 'Cancel', back ?? (async () => { await pass.signOut(); await render() })))))
}

/** The locked screen. */
export async function screen(_root: HTMLElement, _v: PopupView): Promise<void> {
  return unlockScreen()
}
