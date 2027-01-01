// The locked / signed-out card (frames 12, 12b): Touch ID first when the desktop app is paired, a PIN typed here in the frame, the
// password in the popup, "Never on this site". Without a paired desktop app the card offers what this person has: the PIN
// or the password, and no fingerprint. With autoUnlock set the system prompt starts by itself when a desktop app is paired; a cancel
// is reported back (content.ts stops it for this page) and the card goes back to the buttons.
import { logoMark } from '../../../ui/src/logo.ts'
import { tooMany } from '../../../ui/src/rate-limit.ts'
import { bioAsking, bioName, isLinux } from '../platform.ts'
import { AMBER, LOCK_IC, el, emit, icon, send } from './kit.ts'
import type { Ctx } from './kit.ts'

/** The card's top line: the Pass mark, its name, and on the right the site or the lock state. Used by every card of this look. */
export function bar(right?: string | Node, close?: () => void): HTMLElement {
  const h = el('div', 'bar'); h.append(logoMark(16, AMBER), el('span', 'nm', 'Beebeeb Pass'))
  if (close) { const x = el('button', 'x', '', close); x.setAttribute('aria-label', 'Close'); x.append(icon(14, [['path', { d: 'M18 6 6 18M6 6l12 12' }]])); h.append(x) }
  else { const rt = el('span', 'rt'); if (right) rt.append(right); h.append(rt) }
  return h
}
/** Change the site on the right of a bar once the worker has told it. */
export const setRight = (card: HTMLElement, text: string): void => { const r = card.querySelector('.bar .rt'); if (r && !r.childNodes.length) r.textContent = text }

/** The desktop app unlocks: a fingerprint, and on Linux, where that is no sensor, a key (as in the popup). */
const FINGERPRINT = (size: number): SVGElement => isLinux() ? icon(size, [['circle', { cx: '8', cy: '15', r: '4' }], ['path', { d: 'm11 12 9-9m-3 3 3 3' }]]) : icon(size, [
  ['path', { d: 'M12 10a2 2 0 0 0-2 2c0 1.02-.1 2.51-.26 4' }], ['path', { d: 'M14 13.12c0 2.38 0 6.38-1 8.88' }], ['path', { d: 'M17.29 21.02c.12-.6.43-2.3.5-3.02' }],
  ['path', { d: 'M2 12a10 10 0 0 1 18-6' }], ['path', { d: 'M21.8 16c.2-2 .131-5.354 0-6' }], ['path', { d: 'M5 19.5C5.5 18 6 15 6 12a6 6 0 0 1 .34-2' }],
  ['path', { d: 'M8.65 22c.21-.66.45-1.32.57-2' }], ['path', { d: 'M9 6.8a6 6 0 0 1 9 5.2v2' }]])

/** Ask the paired desktop app to unlock (the system prompt). Resolves how it went; 'not_paired' means there is nothing to ask. */
async function tryUnlock(): Promise<'ok' | 'cancelled' | 'failed' | 'not_paired'> {
  const r = await send<{ ok: boolean; error?: string }>({ t: 'frameUnlock' })
  if (r.ok) return 'ok'
  return r.error === 'not_paired' ? 'not_paired' : r.error === 'cancelled' ? 'cancelled' : 'failed'
}

/** `desktop`: a desktop app is paired with this browser (the stored pairing record). Without it the card offers the PIN and the password. */
export interface LockedInfo { host?: string; pin?: boolean; desktop?: boolean }

/** The card body for a locked or signed-out Pass. With autoUnlock set (a real click or focus in a login field, first time on this page) it asks the paired desktop app at once, or opens the PIN field when there is one and no desktop app. */
export function lockedCard(ctx: Ctx, state: string, extra?: HTMLElement, info: LockedInfo = {}): HTMLElement {
  const locked = state === 'locked'
  const card = el('div', 'card')
  const rt = el('span'); if (locked) rt.append(LOCK_IC(), 'Locked')
  card.append(bar(rt))
  const v = el('div', 'lock'); const lf = el('div', 'lf'); card.append(v)
  const site = info.host ? ` for ${info.host}` : ''
  const openPopup = () => { void send({ t: 'openPopup' }); emit({ t: 'close' }) }
  const never = async () => { await send({ t: 'never', on: true }); emit({ t: 'never' }) }
  let over = false
  const done = () => { if (over) return; over = true; emit({ t: 'unlockTried', outcome: 'ok' }); ctx.redraw() }
  const bio = isLinux() ? 'Desktop app' : bioName()
  const hasDesktop = () => !!info.desktop
  let busy = false // only for the PIN
  let turn = 0 // which view stands: an answer that belongs to an earlier one changes nothing
  let asking: ReturnType<typeof tryUnlock> | undefined
  const foot = (pinChip: boolean) => {
    lf.replaceChildren(...(pinChip && info.pin ? [el('button', '', 'PIN', () => pinView())] : []), el('button', 'ul', 'Use password', openPopup), el('button', '', 'Never on this site', never))
  }
  const touch = async (auto: boolean) => {
    const mine = ++turn; promptView()
    asking ??= tryUnlock().finally(() => { asking = undefined })
    const out = await asking
    if (out === 'ok') return done()
    if (mine !== turn) return // the person went on to the PIN
    // The pairing was undone meanwhile: draw the card again without a fingerprint and without the small window.
    if (out === 'not_paired') { info = { ...info, desktop: false }; idleView(); return }
    idleView()
    emit({ t: 'unlockTried', outcome: out })
  }
  function idleView() {
    if (!locked) {
      v.replaceChildren(el('div', 'et', 'Sign in to Pass'), el('div', 'es', `Sign in to fill your login${site}.`))
      const a = el('div', 'acts'); a.append(el('button', 'primary', 'Sign in', openPopup)); v.append(a)
      lf.replaceChildren(el('button', '', 'Never on this site', never)); return
    }
    v.replaceChildren(el('div', 'et', 'Pass is locked'), el('div', 'es', `Unlock to fill your login${site}.`))
    const a = el('div', 'acts')
    if (hasDesktop()) {
      // As before: the desktop app first (Touch ID / Hello), then the PIN if there is one, the password in the foot.
      const t = el('button', 'primary', '', () => void touch(false)); t.append(FINGERPRINT(18), bio); a.append(t)
      if (info.pin) a.append(el('button', '', 'PIN', () => pinView()))
      v.append(a)
      lf.replaceChildren(el('button', '', 'Use password', openPopup), el('button', '', 'Never on this site', never)); return
    }
    // No desktop app paired. Never a word about an app that is not there.
    if (info.pin) { a.append(el('button', 'primary', 'PIN', () => pinView()), el('button', '', 'Use password', openPopup)) }
    else a.append(el('button', 'primary', 'Use password', openPopup))
    v.append(a)
    lf.replaceChildren(el('button', '', 'Never on this site', never))
  }
  function promptView() {
    const pr = el('div', 'pr'); const fp = el('span', 'fp'); fp.append(FINGERPRINT(24))
    const tx = el('div'); tx.append(el('div', 'et', bioAsking()), el('div', 'es', `Unlocking${site}.`)); pr.append(fp, tx)
    v.replaceChildren(pr); foot(true)
  }
  function pinView(err = '') {
    turn++
    const inp = el('input', 'pin'); inp.type = 'password'; inp.inputMode = 'numeric'; inp.maxLength = 6; inp.autocomplete = 'off'; inp.setAttribute('aria-label', 'PIN')
    const msg = el('div', 'err', err)
    const go = async () => {
      if (busy || inp.value.length < 6) return
      busy = true; const r = await send<{ ok: boolean; error?: string; attemptsLeft?: number }>({ t: 'framePin', pin: inp.value }); busy = false
      if (r.ok) return done()
      if (/pin_gone|not_set/.test(r.error ?? '')) return idleView0('The PIN was removed. Use your password.')
      if (r.error === 'session_ended') return idleView0('You were signed out. Use your password.')
      pinView(r.attemptsLeft !== undefined ? `Wrong PIN. ${r.attemptsLeft} ${r.attemptsLeft === 1 ? 'try' : 'tries'} left.` : tooMany(r.error) ?? 'Could not unlock with that PIN.')
    }
    inp.addEventListener('input', () => { inp.value = inp.value.replace(/\D/g, ''); if (inp.value.length >= 6) void go() })
    inp.addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.isTrusted) void go() })
    v.replaceChildren(el('div', 'et', 'Enter your PIN'), el('div', 'es', `Six digits${site}.`), inp, msg)
    lf.replaceChildren(...(hasDesktop() ? [el('button', '', bio, () => void touch(false))] : []), el('button', 'ul', 'Use password', openPopup), el('button', '', 'Never on this site', never))
    setTimeout(() => inp.focus(), 0)
  }
  const idleView0 = (note: string) => { info = { ...info, pin: false }; idleView(); v.append(el('div', 'err', note)) }
  idleView(); card.append(lf)
  if (extra) card.append(extra)
  if (locked && ctx.open.autoUnlock) {
    ctx.open.autoUnlock = false
    if (hasDesktop()) void touch(true)
    else if (info.pin) pinView() // no desktop app: a PIN ready to type in, no system question
  }
  return card
}
