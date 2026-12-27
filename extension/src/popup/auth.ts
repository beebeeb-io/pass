import { plainError } from '../../../ui/src/pass/core.ts'
import { OFFER_SNOOZE, OFFER_SNOOZE_MS } from '../../../ui/src/pass/settings.ts'
import { t } from '../../../ui/src/i18n.ts'
import { halfSignIn, isWrongCode, verifyCode } from '../../../ui/src/second-factor.ts'
import { logoMark } from '../../../ui/src/logo.ts'
import { icon as uiIcon } from '../../../ui/src/app/dom.ts'
import { bioName, isWindows } from '../platform.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, icon as realIcon, show, markBad, svgEl, openVaultTab } from './common.ts'
import { render, signOutAsked } from './router.ts'

/** Looks of frames 09-11, 43-47. popup.css is not this task's file, and the page's CSP bars <style>, so the sheet is adopted (CSSOM). */
const CSS = `
.lk { display: flex; flex-direction: column; align-items: stretch; min-height: 100%; padding: 0 2px; box-sizing: border-box; }
.lk-bar { display: flex; align-items: center; justify-content: space-between; height: 36px; margin-top: 20px; flex: none; }
.lk-bar.slim { height: 24px; }
.lk-brand { display: inline-flex; align-items: center; gap: 8px; font-size: 14px; font-weight: 600; color: var(--ink); }
.lk-theme { width: 36px; height: 36px; min-height: 0; padding: 0; border: 0; border-radius: 10px; background: var(--cp-bg); box-shadow: var(--cp-sh); color: var(--ink-2); }
.lk h1 { margin: 0; font-size: 22px; line-height: 28px; font-weight: 600; text-align: center; color: var(--ink); }
.lk .lk-sub { margin: 4px 0 0; font-size: 13px; line-height: 18px; text-align: center; color: var(--ink-3); }
.lk .lk-sub.bad { color: var(--red-text); }
.lk-foot { margin-top: auto; padding: 0 0 22px; display: flex; flex-direction: column; align-items: center; gap: 8px; font-size: 12px; line-height: 16px; color: var(--ink-3); text-align: center; }
.lk-foot .ic { vertical-align: -3px; margin-right: 6px; }
.lk-foot b { color: var(--ink); font-weight: 700; }
.lk button.link, .lk a.link { background: none; border: 0; min-height: 0; padding: 0; font-size: 13px; line-height: 18px; color: var(--ink-2); text-decoration: underline; text-underline-offset: 2px; }
.lk-links { display: flex; justify-content: center; align-items: center; gap: 10px; margin-top: 12px; color: var(--ink-3); }
.lk-form { display: flex; flex-direction: column; gap: 10px; margin: 0; padding: 0; width: 100%; }
.lk-field { position: relative; display: flex; align-items: center; gap: 12px; height: 62px; padding: 0 12px 0 14px; border-radius: 12px; background: var(--well, var(--cp-bg)); box-shadow: inset 0 0 0 1px var(--hairline); box-sizing: border-box; color: var(--ink-3); }
.lk-field:focus-within { box-shadow: inset 0 0 0 1px var(--amber-deep), 0 0 0 3px color-mix(in oklch, var(--amber) 14%, transparent); }
.lk-field[aria-invalid="true"] { box-shadow: inset 0 0 0 1px var(--red), 0 0 0 3px color-mix(in oklch, var(--red) 14%, transparent); }
.lk-field .lk-in { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.lk-field .lk-lbl { font-size: 11px; line-height: 14px; color: var(--ink-3); }
.lk-field input, .lk-field textarea { height: 22px; padding: 0; border: 0; background: transparent; box-shadow: none; font-size: 16px; line-height: 22px; color: var(--ink); width: 100%; outline: none; }
.lk-field input[aria-invalid="true"] { box-shadow: none; outline: none; } /* the red ring is on the field, not on the input inside it */
.lk-field input[type=password] { letter-spacing: .12em; }
.lk-field textarea { height: auto; font-size: 14px; line-height: 20px; resize: none; }
.lk-field.tall { height: auto; min-height: 96px; padding-top: 12px; padding-bottom: 12px; align-items: flex-start; }
.lk-field .lk-eye { width: 32px; height: 32px; min-height: 0; padding: 0; border: 0; border-radius: 8px; background: var(--cp-bg); color: var(--ink-2); flex: none; }
.lk-go { height: 48px; min-height: 48px; border-radius: var(--r-main); border: 0; font-size: 15px; font-weight: 700; background: var(--amber); color: var(--on-amber); width: 100%; }
.lk-go:hover:not(:disabled) { background: var(--amber-hover); } .lk-go:active:not(:disabled) { background: var(--amber-press); }
.lk-go[disabled] { opacity: .6; }
.lk-alt { height: 44px; min-height: 44px; border-radius: var(--r-main); border: 0; width: 100%; font-size: 14px; font-weight: 600; background: var(--card); color: var(--ink); box-shadow: inset 0 0 0 1px var(--hairline), var(--cp-sh); }
.lk-banner { display: flex; gap: 10px; align-items: flex-start; padding: 12px 14px; border-radius: 12px; font-size: 13px; line-height: 18px; color: var(--red-text); background: color-mix(in oklch, var(--red) 14%, var(--ground)); box-shadow: inset 0 0 0 1px color-mix(in oklch, var(--red) 22%, transparent); }
.lk-banner .ic { flex: none; margin-top: 1px; }
.lk-cells { display: flex; justify-content: center; gap: 8px; margin-top: 17px; }
.lk-cells input { width: 46px; height: 60px; padding: 0; text-align: center; font-size: 22px; font-family: var(--mono); border-radius: 12px; background: var(--well, var(--cp-bg)); border: 0; box-shadow: inset 0 0 0 1px var(--hairline); color: var(--ink); }
.lk-cells input:focus { outline: none; box-shadow: inset 0 0 0 1px var(--amber-deep), 0 0 0 3px color-mix(in oklch, var(--amber) 14%, transparent); }
.lk-what { margin: 0 0 12px; padding: 0; list-style: none; display: flex; flex-direction: column; gap: 8px; }
.lk-what li { display: flex; gap: 12px; align-items: center; padding: 10px 12px; border-radius: 12px; background: var(--card); box-shadow: inset 0 0 0 1px var(--hairline), var(--cp-sh); font-size: 12px; line-height: 16px; color: var(--ink-3); }
.lk.lk-err .lk-what { display: none; } /* an error takes the cards' room so the form and its buttons stay inside the 600 px popup (frames 45, 46) */
.lk-what li .ic { flex: none; color: var(--ink-2); }
.lk-what li b { display: block; font-size: 13px; line-height: 18px; color: var(--ink); font-weight: 600; }
.lk-offer-scrim { position: fixed; inset: 0; z-index: 80; background: oklch(0 0 0 / .55); display: flex; align-items: flex-end; }
.lk-offer { width: 100%; height: 342px; box-sizing: border-box; padding: 26px 22px 0; border-radius: 20px 20px 0 0; background: var(--card); box-shadow: var(--glass-sh); display: flex; flex-direction: column; align-items: center; text-align: center; }
.lk-offer .tid-s { width: 56px; height: 56px; border-radius: 50%; display: grid; place-items: center; background: var(--cp-bg); box-shadow: var(--cp-sh); color: var(--amber); }
.lk-offer h2 { margin: 18px 0 0; font-size: 22px; line-height: 28px; font-weight: 600; }
.lk-offer p { margin: 8px 0 20px; font-size: 13px; line-height: 21px; color: var(--ink-3); }
.lk-offer .lk-go, .lk-offer .lk-alt { width: 100%; }
.lk-offer .lk-alt { margin-top: 12px; }
.lk-offer button.link { margin-top: 14px; }
`

const adopted = new Set<string>()
/** One adopted sheet per piece of CSS. A DOM without constructable sheets (the unit tests') skips it. */
export function adoptCss(css: string): void {
  if (adopted.has(css)) return
  try {
    const S = (globalThis as { CSSStyleSheet?: typeof CSSStyleSheet }).CSSStyleSheet
    if (!S || !('adoptedStyleSheets' in document)) return
    const sh = new S(); sh.replaceSync(css)
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sh]
    adopted.add(css)
  } catch { /* unstyled rather than broken */ }
}
export const lockStyles = (): void => adoptCss(CSS)

/** The envelope for the Email field (common.ts has no mail icon and is not this task's file). */
function mailIcon(): Node {
  if (typeof document.createElementNS !== 'function') return icon('')
  const s = svgEl('svg', { class: 'ic', width: '16', height: '16', viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.7', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' })
  s.append(svgEl('rect', { x: '3', y: '5.5', width: '18', height: '13', rx: '2.5' }), svgEl('path', { d: 'm4 8 8 5.5L20 8' }))
  return s
}

const el = h
/** Icons need a real SVG document; the unit tests' small DOMs have none, so they get an empty span. */
export const icon = (name: string, size = 16): Node => (typeof document.createElementNS === 'function' ? realIcon(name, size) : h('span', { class: 'ic' }))

/** Header of 09-11 (brand left, theme button right) or of 43-47 (brand only, slimmer). */
export function lockBar(theme = true, beta = false): HTMLElement {
  const mark = typeof document.createElementNS === 'function' ? logoMark(22) : el('span', { class: 'dot' })
  const btn = el('button', { class: 'lk-theme', type: 'button', title: 'Theme', 'aria-label': 'Theme' }, icon('sun', 18))
  btn.addEventListener('click', async () => {
    const cur = await pass.getSetting('theme').catch(() => 'system')
    const next = cur === 'light' ? 'dark' : 'light'
    try { document.documentElement.style.colorScheme = next } catch { /* no root */ }
    void pass.setSetting('theme', next as never).catch(() => undefined)
  })
  return el('div', { class: 'lk-bar' + (theme ? '' : ' slim') }, el('span', { class: 'lk-brand' }, mark, 'Beebeeb Pass', ...(beta ? [betaPill()] : [])), ...(theme ? [btn] : []))
}

/** "1 hour", "15 minutes", "30 days": the auto-lock setting (frame 33) in words. */
export function stayWords(min: number): string {
  if (min >= 1440 && min % 1440 === 0) return min === 1440 ? '1 day' : min / 1440 + ' days'
  if (min >= 60 && min % 60 === 0) return min === 60 ? '1 hour' : min / 60 + ' hours'
  return min === 1 ? '1 minute' : min + ' minutes'
}
export async function stayLine(after = false): Promise<HTMLElement> {
  const min = await pass.autoLockMinutes().catch(() => 0)
  if (!min) return el('p', { class: 'lk-sub' })
  return after
    ? el('p', { class: 'lk-sub' }, 'Stays unlocked for ', el('b', { style: 'color: var(--ink); font-weight: 700' }, stayWords(min)), ' after this')
    : el('p', { class: 'lk-sub' }, icon('lock', 14), 'Stays unlocked for ' + stayWords(min))
}

/** Frame 11 / 43 field: icon, small label, value; a password gets the eye. */
export function lkField(label: string, input: HTMLInputElement | HTMLTextAreaElement, ic: string | Node, eye = false): HTMLElement {
  const box = el('div', { class: 'lk-field' }, typeof ic === 'string' ? icon(ic, 16) : ic, el('label', { class: 'lk-in' }, el('span', { class: 'lk-lbl' }, label), input))
  if (eye && input.tagName === 'INPUT') {
    const field = input as HTMLInputElement
    const b = el('button', { class: 'lk-eye', type: 'button', title: 'Show password', 'aria-label': 'Show password', 'aria-pressed': 'false' }, icon('eye', 16))
    b.addEventListener('click', () => {
      const on = field.type === 'password'
      field.type = on ? 'text' : 'password'
      b.setAttribute('aria-pressed', String(on)); b.replaceChildren(icon(on ? 'eye-off' : 'eye', 16))
    })
    box.append(b)
  }
  return box
}
const invalid = (box: Element, on: boolean) => on ? box.setAttribute('aria-invalid', 'true') : box.removeAttribute('aria-invalid')

export function banner(kind: 'shield' | 'info', text: string): HTMLElement {
  return el('div', { class: 'lk-banner', role: 'alert' }, icon(kind === 'shield' ? 'shield' : 'zap', 16), el('span', {}, text))
}
export const offline = (m: string) => /fetch|network|offline|unreachable|timeout|failed to|econn|502|503|504|cannot reach/i.test(m)
export const OFFLINE_TEXT = 'Cannot reach Beebeeb. You may be offline, or the service is down. Nothing is lost and your vault stays locked.'

export interface AuthOpts { sessionEnded?: boolean; /** Called after a good unlock instead of render(). */ after?: () => Promise<void> | void; /** Row under the button. */ links?: Node[] }

/** Password forms. 'unlock' asks pass.unlock, 'sign-in' pass.signIn; failures show as 45 (wrong) or 46 (offline) with the field red. */
export function authForm(kind: 'sign-in' | 'unlock', email: string, opts: AuthOpts | boolean = {}) {
  const o: AuthOpts = typeof opts === 'boolean' ? { sessionEnded: opts } : opts
  const ended = !!o.sessionEnded
  const slot = el('div', { class: 'lk-slot', style: 'display: contents' })
  const em = el('input', { type: 'email', autocomplete: 'username', value: email, ...(kind === 'unlock' ? { readonly: '', hidden: '' } : email ? {} : { autofocus: '' }) })
  const pw = el('input', { type: 'password', autocomplete: 'current-password', ...(kind === 'unlock' || email ? { autofocus: '' } : {}) })
  const pwBox = lkField('Account password', pw, 'lock', true)
  const label = kind === 'sign-in' || ended ? 'Sign in' : 'Unlock'
  const go = el('button', { class: 'lk-go', type: 'submit', ...(kind === 'unlock' ? { style: 'margin-top: 6px' } : {}) }, label) // frame 11: 16 px between field and button
  const form = el('form', { class: 'lk-form' }, slot,
    ...(kind === 'unlock' ? [em] : [lkField('Email', em, mailIcon())]), pwBox, go)
  const retry = el('button', { class: 'lk-go', type: 'submit' }, 'Try again')
  let wasOffline = false
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    if (!pw.value || (kind === 'sign-in' && !em.value.trim())) {
      slot.replaceChildren(banner('shield', kind === 'sign-in' ? 'Enter your email and your password.' : 'Enter your password.'))
      form.closest('.lk')?.classList.add('lk-err'); invalid(pwBox, true)
      return
    }
    go.setAttribute('disabled', ''); retry.setAttribute('disabled', '')
    try {
      const out = await (kind === 'sign-in' ? pass.signIn(em.value.trim(), pw.value) : pass.unlock(pw.value))
      if (out === 'second_factor') return secondFactorScreen(em.value.trim() || email, pw.value)
      if (o.after) await o.after(); else await render()
      if (kind === 'unlock' && !ended) void maybeOffer()
    } catch (e) {
      const m = (e as Error).message ?? ''
      wasOffline = offline(m)
      form.closest('.lk')?.classList.add('lk-err')
      slot.replaceChildren(banner(wasOffline ? 'info' : 'shield', wasOffline ? OFFLINE_TEXT : plainError(m, kind === 'unlock')))
      invalid(pwBox, !wasOffline); markBad(pw, !wasOffline)
      if (wasOffline) { go.replaceWith(retry); if (!form.querySelector('.lk-offline')) form.append(el('button', { class: 'lk-alt lk-offline', type: 'button', onclick: () => openVaultTab() }, 'Open the offline copy')) }
      go.removeAttribute('disabled'); retry.removeAttribute('disabled')
      pw.focus()
    }
  })
  pw.addEventListener('input', () => { invalid(pwBox, false); markBad(pw, false) })
  return form
}

export const betaPill = () => el('span', { class: 'beta-pill' }, 'Beta')

export async function signInScreen() {
  lockStyles()
  const [email, info] = await Promise.all([pass.email().catch(() => ''), pass.lockInfo().catch(() => undefined)])
  const ended = !!info?.ended
  const links = el('div', { class: 'lk-links' },
    el('button', { class: 'link', type: 'button', onclick: () => openVaultTab('#forgot') }, 'Forgot password?'), '·',
    el('button', { class: 'link', type: 'button', onclick: () => openVaultTab('#welcome-account') }, 'Create an account'))
  // The QR needs a page that stays open while the other device approves: a popup closes when it loses focus.
  // Its own row: three links do not fit side by side in 380 px (the row was clipped at both edges).
  const another = el('div', { class: 'lk-links', style: 'margin-top: 8px' },
    el('button', { class: 'link', type: 'button', onclick: () => openVaultTab('#signin-device') }, 'Sign in with another device'))
  const wi = (n: string): Node => (typeof document.createElementNS === 'function' ? uiIcon(n, 18) : el('span', { class: 'ic' }))
  const what = el('ul', { class: 'lk-what' },
    el('li', {}, wi('laptop'), el('span', {}, el('b', {}, 'Encrypted in this browser'), "Your password unlocks the key. Beebeeb can't read what is in your vault.")),
    el('li', {}, wi('server'), el('span', {}, el('b', {}, 'Stored in Europe'), 'Beebeeb keeps the sealed blob and cannot open it.')))
  show(el('div', { class: 'lk' }, lockBar(false, true), el('h1', { style: 'margin-top: 22px' }, ended ? t('auth.signin.ended') : 'Sign in, or start a new vault.'),
    el('p', { class: 'lk-sub', style: 'margin-bottom: 14px' }, ended ? t('auth.signin.ended.body') + (info?.lost ? ' ' + t('lockscreen.lost') : '') : 'Beebeeb Pass fills logins, two-factor codes and passkeys. Use your beebeeb.io account.'),
    ...(ended ? [] : [what]), authForm('sign-in', email), links, another,
    el('div', { class: 'lk-foot' }, el('span', {}, icon('lock', 14), 'Your password never leaves this device.'))))
}

/** Frame 44: six cells, paste fills them, the sixth digit submits. A backup code (not six digits) goes in through the link. */
export function secondFactorScreen(email: string, password: string) {
  let again: { email: string; password: string } | undefined = { email, password } // for this screen only
  const half = halfSignIn()
  lockStyles()
  let backup = false
  const err = el('div', { hidden: '' })
  const cells = Array.from({ length: 6 }, (_, i) => el('input', { type: 'text', inputmode: 'numeric', maxlength: '1', autocomplete: i ? 'off' : 'one-time-code', 'aria-label': 'Digit ' + (i + 1), ...(i ? {} : { autofocus: '' }) }))
  const rec = el('input', { type: 'text', autocomplete: 'off', spellcheck: 'false', 'aria-label': 'Backup code' })
  const recBox = lkField('Backup code', rec, 'key'); recBox.setAttribute('hidden', '')
  const row = el('div', { class: 'lk-cells' }, ...cells)
  const go = el('button', { class: 'lk-go', type: 'submit' }, 'Verify')
  const form = el('form', { class: 'lk-form', style: 'margin-top: 0' }, err, row, recBox, go)
  const code = () => backup ? rec.value.trim() : cells.map((c) => c.value).join('')
  const send = async () => {
    go.setAttribute('disabled', '')
    try { await verifyCode(pass, code(), half, again); again = undefined; await render() } catch (e) {
      const m = (e as Error).message ?? ''
      err.replaceChildren(offline(m) ? banner('info', OFFLINE_TEXT) : banner('shield', isWrongCode(e) ? t('auth.twofa.wrong') : plainError(m))); err.removeAttribute('hidden')
      go.removeAttribute('disabled')
      if (!backup) { cells.forEach((c) => (c.value = '')); cells[0].focus() } else rec.focus()
    }
  }
  const fill = (from: number, digits: string) => {
    const d = digits.replace(/\D/g, '').slice(0, 6 - from)
    for (let i = 0; i < d.length; i++) cells[from + i].value = d[i]
    cells[Math.min(from + d.length, 5)].focus()
    if (cells.every((c) => c.value)) void send()
  }
  cells.forEach((c, i) => {
    c.addEventListener('input', () => { if (c.value.length > 1 || /\D/.test(c.value)) { const v = c.value; c.value = ''; fill(i, v) } else fill(i, c.value) })
    c.addEventListener('paste', (ev) => { ev.preventDefault(); fill(0, (ev as ClipboardEvent).clipboardData?.getData('text') ?? '') })
    c.addEventListener('keydown', (ev) => { if ((ev as KeyboardEvent).key === 'Backspace' && !c.value && i) { cells[i - 1].value = ''; cells[i - 1].focus() } })
  })
  form.addEventListener('submit', (ev) => { ev.preventDefault(); void send() })
  const sub = el('p', { class: 'lk-sub' }, 'Enter the 6-digit code from your authenticator app.')
  const toggle = el('button', { class: 'link', type: 'button' }, 'Use a backup code')
  toggle.addEventListener('click', () => {
    backup = !backup
    row.hidden = backup; recBox.hidden = !backup
    if (backup) { row.setAttribute('hidden', ''); recBox.removeAttribute('hidden'); rec.focus() } else { recBox.setAttribute('hidden', ''); row.removeAttribute('hidden'); cells[0].focus() }
    toggle.textContent = backup ? 'Use the 6-digit code' : 'Use a backup code'
    sub.textContent = backup ? 'Enter one of your backup codes.' : 'Enter the 6-digit code from your authenticator app.'
  })
  show(el('div', { class: 'lk' }, lockBar(false), el('h1', { style: 'margin-top: 30px' }, 'Two-factor authentication'), sub, form,
    el('div', { class: 'lk-links' }, toggle),
    el('div', { class: 'lk-foot' }, el('button', { class: 'link', type: 'button', onclick: async () => { again = undefined; await pass.lock(); await render() } }, icon('back', 14), 'Back to email'))))
}

/** The API said 401: the session was revoked elsewhere. 43's layout: the account is known, so only the password is asked. */
export async function sessionEndedScreen(note?: string) {
  lockStyles()
  const [email, info] = await Promise.all([pass.email().catch(() => ''), pass.lockInfo().catch(() => undefined)])
  show(el('div', { class: 'lk' }, lockBar(false), el('h1', { style: 'margin-top: 30px' }, 'You were signed out'),
    el('p', { class: 'lk-sub', style: 'margin-bottom: 25px' }, 'Your session ended. Enter your password to sign in again.' + (info?.lost ? ' ' + t('lockscreen.lost') : '')),
    ...(email ? [el('p', { class: 'lk-sub', style: 'margin: -17px 0 17px; color: var(--ink-2)' }, email)] : []),
    ...(note ? [el('div', { style: 'margin-bottom: 10px' }, banner('shield', note))] : []),
    authForm('unlock', email, true),
    el('div', { class: 'lk-links' }, el('button', { class: 'link', type: 'button', onclick: () => openVaultTab('#forgot') }, 'Forgot password?'), '·', el('button', { class: 'link', type: 'button', onclick: () => void signOutAsked() }, 'Use another account')),
    el('div', { class: 'lk-foot' }, el('span', {}, icon('lock', 14), 'Your password never leaves this device.'))))
}

// ---- frame 47: the unlock-faster offer ----
/** Offered to people on a Mac or Windows PC whose desktop link is not set up yet. The popup cannot probe the sensor itself. */
export async function offerWanted(now = Date.now()): Promise<boolean> {
  if (!pass.desktopStatus) return false
  if (!/mac|win/i.test((globalThis.navigator as Navigator | undefined)?.platform ?? '')) return false
  const [st, until] = await Promise.all([pass.desktopStatus().catch(() => undefined), pass.getSetting(OFFER_SNOOZE as never).catch(() => 0) as Promise<number>])
  return !!st?.host && !st.paired && !(Number(until) > now)
}
export async function maybeOffer(): Promise<void> {
  try {
    if (!(await offerWanted())) return
    // Shown once: the snooze is written when the sheet opens, so a reopen does not repeat it.
    void pass.setSetting(OFFER_SNOOZE as never, (Date.now() + OFFER_SNOOZE_MS) as never).catch(() => undefined)
    lockStyles()
    const bio = bioName()
    const close = () => scrim.remove()
    const never = () => { void pass.setSetting(OFFER_SNOOZE as never, (Date.now() + 3650 * 24 * 3600 * 1000) as never).catch(() => undefined); close() }
    const fp = typeof document.createElementNS !== 'function' ? el('span') : svgEl('svg', { width: '28', height: '28', viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.6', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' })
    if (fp.tagName !== 'SPAN') for (const d of FINGERPRINT) fp.append(svgEl('path', { d }))
    const scrim = el('div', { class: 'lk-offer-scrim' }, el('div', { class: 'lk-offer', role: 'dialog', 'aria-label': 'Turn on ' + bio },
      el('span', { class: 'tid-s' }, fp),
      el('h2', {}, 'Turn on ' + bio + '?'),
      el('p', {}, (isWindows() ? 'Unlock with your face, fingerprint or PIN' : 'Unlock in one touch') + ' next time, instead of typing your password.'),
      el('button', { class: 'lk-go', type: 'button', onclick: () => { close(); openVaultTab('#welcome-desktop') } }, 'Turn on ' + bio),
      el('button', { class: 'lk-alt', type: 'button', onclick: close }, 'Not now'),
      el('button', { class: 'link', type: 'button', onclick: never }, 'Do not ask again')))
    document.body.append(scrim)
  } catch { /* an offer never breaks an unlock */ }
}

export const FINGERPRINT = [
  'M12 10a2 2 0 0 0-2 2c0 1.02-.1 2.51-.26 4', 'M14 13.12c0 2.38 0 6.38-1 8.88', 'M17.29 21.02c.12-.6.43-2.3.5-3.02',
  'M2 12a10 10 0 0 1 18-6', 'M21.8 16c.2-2 .131-5.354 0-6', 'M5 19.5C5.5 18 6 15 6 12a6 6 0 0 1 .34-2',
  'M8.65 22c.21-.66.45-1.32.57-2', 'M9 6.8a6 6 0 0 1 9 5.2v2',
]

/** The sign-in family of screens: signed out, not enabled, second factor, session ended. */
export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  if (v.screen === 'list') return signInScreen()
}
