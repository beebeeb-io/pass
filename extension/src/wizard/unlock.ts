// Wizard step 4 (Unlock): Touch ID / Windows Hello (recommended when the desktop app is paired), a six-digit PIN, or the
// password itself, how long to stay unlocked, and lock on sleep. Settings go through the existing getSetting/setSetting
// and setPin; the system sheet on the right is a picture.
import { h, icon } from '../../../ui/src/app/dom.ts'
import { logoMark } from '../../../ui/src/logo.ts'
import { BROWSER_CLOSE_MIN, STAY_UNLOCKED_CHOICES } from '../../../ui/src/pass/types.ts'
import { bioName, bioWith, isLinux, isWindows } from '../platform.ts'
import type { WizardCtx } from './index.ts'

export type Method = 'bio' | 'pin' | 'password'
export const DEFAULT_STAY = 60

/** Touch ID / Hello is the recommended way only when the desktop app is paired; otherwise the PIN is. Never the password. */
export const recommended = (paired: boolean): Method => (paired ? 'bio' : 'pin')
export const stayLabel = (min: number): string => (min === 15 ? '15 min' : min === 60 ? '1 hour' : min === 240 ? '4 hours' : min === BROWSER_CLOSE_MIN ? 'Browser closes' : min + ' min')
export const stayPhrase = (min: number): string => (min === BROWSER_CLOSE_MIN ? 'until the browser closes' : 'for ' + stayLabel(min))
export const unlockSummary = (m: Method, min: number, win = isWindows()): string =>
  (m === 'bio' ? bioName(win) + ' on' : m === 'password' ? 'Password' : 'PIN on') + ', stays unlocked ' + stayPhrase(min)
/** Six digits, as the wasm check says; asked here too so the button can say it before the round trip. */
export const pinShape = (p: string): boolean => /^\d{6}$/.test(p)

export function step(w: WizardCtx): HTMLElement {
  const { pass } = w
  const win = isWindows()
  const linux = !win && isLinux()
  const bio = bioName(win, linux)
  let paired = w.summary.desktop === 'paired'
  let method: Method = recommended(paired)
  let stay = DEFAULT_STAY
  let sleep = true
  const main = h('div', { class: 'wz-split' })
  const err = h('div', { class: 'wz-err', role: 'alert', hidden: true })
  const mk = (label: string) => h('input', { type: 'password', inputmode: 'numeric', maxlength: '6', autocomplete: 'new-password', 'aria-label': label }) as HTMLInputElement
  const pinA = mk('New PIN'), pinB = mk('Repeat the PIN')
  const field = (label: string, input: HTMLInputElement) => h('div', { class: 'wz-inf' }, h('div', { class: 'col' }, h('label', {}, label), input))

  const optCard = (m: Method, ico: string, title: string, sub: string, rec: boolean) => {
    const on = method === m
    const card = h('button', { type: 'button', class: 'wz-opt wz-optb' + (on ? ' on' : ''), role: 'radio', 'aria-checked': on ? 'true' : 'false',
            onclick: () => { method = m; err.hidden = true; draw() } },
      h('span', { class: 'ico' }, icon(ico, 20)),
      h('div', { class: 'col' }, h('b', {}, title, ...(rec ? [' ', h('span', { class: 'wz-tag' }, 'Recommended')] : [])), h('div', { class: 'd2' }, sub),
        ...(m === 'bio' && !paired ? [h('div', { class: 'd2' }, 'Needs the Beebeeb Pass app on this computer.')] : [])),
      h('span', { class: 'wz-radio' }, on ? icon('check', 14) : ''))
    return card
  }

  const seg = h('div', { class: 'wz-seg', role: 'group', 'aria-label': 'Stay unlocked for' },
    ...STAY_UNLOCKED_CHOICES.map((m) => h('button', { type: 'button', class: m === stay ? 'on' : '', 'aria-pressed': m === stay ? 'true' : 'false', onclick: () => { stay = m; draw() } }, stayLabel(m))))
  const toggle = h('button', { type: 'button', class: 'wz-sw', role: 'switch', 'aria-checked': sleep ? 'true' : 'false', 'aria-label': 'Lock when the computer sleeps',
    onclick: () => { sleep = !sleep; draw() } }, h('span', {}))

  const go = h('button', { class: 'wz-pbtn', type: 'button' }) as HTMLButtonElement
  go.addEventListener('click', async () => {
    err.hidden = true
    if (method === 'pin') {
      if (!pinShape(pinA.value)) { err.textContent = 'Use six digits.'; err.hidden = false; return pinA.focus() }
      if (pinA.value !== pinB.value) { err.textContent = 'The two PINs do not match.'; err.hidden = false; return pinB.focus() }
    }
    go.setAttribute('disabled', '')
    if (method === 'bio') {
      // Only the pairing makes this work: without one the popup would keep asking for the password.
      paired = !!(await pass.desktopStatus?.().catch(() => undefined))?.paired
      if (!paired) {
        err.textContent = 'Pair the desktop app first: go back one step, or choose a PIN.'
        err.hidden = false; go.removeAttribute('disabled'); return
      }
      w.summary.desktop = 'paired'
    }
    try {
      // The password way takes away a PIN that was set before; otherwise that PIN would still open Pass.
      if (method === 'pin') await pass.setPin(pinA.value)
      else if (method === 'password' && (await pass.lockInfo()).pin) await pass.removePin()
      await pass.setSetting('autoLockMin', stay)
      await pass.setSetting('lockOnSleep', sleep)
    } catch (e) {
      const m = e instanceof Error ? e.message : String(e)
      err.textContent = /pin_invalid/.test(m) ? 'Use six digits.' : /^locked$/i.test(m) ? 'Pass is locked. Unlock it with the Beebeeb Pass icon in your browser, then try again.' : m || 'Could not save this.'
      err.hidden = false; go.removeAttribute('disabled'); return
    }
    w.summary.unlock = unlockSummary(method, stay, win)
    w.next()
  })

  const sheet = () => h('div', { class: 'wz-vis' },
    h('div', { 'aria-hidden': 'true', class: 'wz-sheet' },
      h('div', { class: 'sh-app' }, logoMark(56)),
      h('b', {}, win ? 'Verify your identity to unlock Beebeeb Pass.' : 'Touch ID or enter your password to unlock Beebeeb Pass.'),
      h('span', { class: 'sh-fp' }, icon('fingerprint', 44)),
      h('small', {}, bio),
      h('div', { class: 'sh-btn' }, win ? 'Use PIN...' : 'Use Password...'),
      h('div', { class: 'sh-btn' }, 'Cancel')),
    h('p', { class: 'wz-why wz-c' }, 'This is the prompt ' + (win ? 'Windows' : 'macOS') + ' shows. Beebeeb Pass never sees your fingerprint.'))

  function draw(): void {
    pinA.value = method === 'pin' ? pinA.value : ''
    go.textContent = method === 'pin' ? 'Set PIN' : method === 'password' ? 'Keep using my password' : linux ? 'Unlock with ' + bioWith(win, linux) : 'Turn on ' + bio
    main.replaceChildren(
      h('div', { class: 'wz-cl' }, h('div', {},
        h('h1', {}, 'Choose how you unlock.'), h('p', { class: 'wz-lead' }, 'You should not type your password all day.'),
        h('div', { role: 'radiogroup', 'aria-label': 'Unlock method' },
          optCard('bio', linux ? 'key' : 'fingerprint', bio, win ? 'Your face, fingerprint or PIN through Windows Hello.' : linux ? 'Unlock the desktop app and this browser opens with it.' : 'Or your Mac password. On Windows this is Windows Hello.', recommended(paired) === 'bio'),
          optCard('pin', 'lock', 'PIN', 'Six digits. Three wrong tries remove it and sign you out.', recommended(paired) === 'pin'),
          optCard('password', 'key', 'Password', 'Type your password each time Pass is locked.', false)),
        ...(method === 'pin' ? [h('div', { class: 'wz-fields wz-pins' }, field('New PIN', pinA), field('Repeat the PIN', pinB))] : []),
        h('div', { class: 'wz-codelab wz-stay' }, 'Stay unlocked for'), seg,
        h('div', { class: 'wz-sleep' },
          h('div', {}, h('b', {}, 'Lock when the computer sleeps'), h('div', { class: 'd2' }, 'Recommended on laptops you carry around.')), toggle),
        err,
        h('div', { class: 'wz-acts' }, go, h('button', { class: 'wz-ghost', type: 'button', onclick: () => w.back() }, 'Back')))),
      ...(method === 'bio' && !linux ? [sheet()] : []))
    if (method === 'pin') pinA.focus()
  }

  draw()
  void (async () => {
    try { const s = await pass.desktopStatus?.(); if (s?.paired && !paired) { paired = true; if (method === 'pin' && !pinA.value) method = 'bio'; draw() } } catch { /* stays on the PIN */ }
    try { stay = await pass.getSetting('autoLockMin') ?? stay; if (!(STAY_UNLOCKED_CHOICES as readonly number[]).includes(stay)) stay = DEFAULT_STAY } catch { /* default */ }
    try { sleep = (await pass.getSetting('lockOnSleep')) !== false } catch { /* default on */ }
    draw()
  })()
  return main
}
