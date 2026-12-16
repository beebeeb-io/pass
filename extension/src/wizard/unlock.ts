// Wizard step 4 (Unlock): Touch ID / Windows Hello (recommended when the desktop app is paired) or a six-digit PIN, how long to stay
// unlocked, and lock on sleep. Settings go through the existing getSetting/setSetting and setPin; the system sheet on the right is a picture.
import { h, icon } from '../../../ui/src/app/dom.ts'
import { BROWSER_CLOSE_MIN, STAY_UNLOCKED_CHOICES } from '../../../ui/src/pass/types.ts'
import type { WizardCtx } from './index.ts'

export type Method = 'bio' | 'pin'
export const DEFAULT_STAY = 60

export const isWindows = (ua = typeof navigator === 'undefined' ? '' : navigator.userAgent): boolean => /Win/i.test(ua) && !/Mac/i.test(ua)
export const bioName = (win = isWindows()): string => (win ? 'Windows Hello' : 'Touch ID')
/** Touch ID / Hello is the recommended way only when the desktop app is paired; otherwise the PIN is. */
export const recommended = (paired: boolean): Method => (paired ? 'bio' : 'pin')
export const stayLabel = (min: number): string => (min === 15 ? '15 min' : min === 60 ? '1 hour' : min === 240 ? '4 hours' : min === BROWSER_CLOSE_MIN ? 'Browser closes' : min + ' min')
export const stayPhrase = (min: number): string => (min === BROWSER_CLOSE_MIN ? 'until the browser closes' : 'for ' + stayLabel(min))
export const unlockSummary = (m: Method, min: number, win = isWindows()): string =>
  (m === 'bio' ? bioName(win) : 'PIN') + ' on, stays unlocked ' + stayPhrase(min)
/** Six digits, as the wasm check says; asked here too so the button can say it before the round trip. */
export const pinShape = (p: string): boolean => /^\d{6}$/.test(p)

export function step(w: WizardCtx): HTMLElement {
  const { pass } = w
  const win = isWindows()
  const bio = bioName(win)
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
    const card = h('button', { type: 'button', class: 'wz-opt', role: 'radio', 'aria-checked': on ? 'true' : 'false',
      style: 'width:100%;text-align:left;border:0;color:inherit;margin-bottom:10px;cursor:pointer;' + (on ? 'box-shadow:var(--elev-card),0 0 0 1.5px var(--amber)' : ''),
      onclick: () => { method = m; err.hidden = true; draw() } },
      h('span', { class: 'ico' }, icon(ico, 20)),
      h('div', { class: 'col', style: 'flex:1' }, h('b', {}, title, ...(rec ? [' ', h('span', { class: 'wz-tag' }, 'Recommended')] : [])), h('div', { class: 'd2' }, sub)),
      h('span', { style: 'color:var(--amber)' }, on ? icon('check', 18) : h('span', {})))
    return card
  }

  const seg = h('div', { class: 'wz-seg', role: 'group', 'aria-label': 'Stay unlocked for' },
    ...STAY_UNLOCKED_CHOICES.map((m) => h('button', { type: 'button', class: m === stay ? 'on' : '', 'aria-pressed': m === stay ? 'true' : 'false', onclick: () => { stay = m; draw() } }, stayLabel(m))))
  const toggle = h('button', { type: 'button', role: 'switch', 'aria-checked': sleep ? 'true' : 'false', 'aria-label': 'Lock when the computer sleeps',
    style: 'width:44px;height:26px;border-radius:999px;border:0;padding:3px;display:flex;flex:none;cursor:pointer;justify-content:' + (sleep ? 'flex-end' : 'flex-start') + ';background:' + (sleep ? 'var(--jewel)' : 'var(--well)'),
    onclick: () => { sleep = !sleep; draw() } }, h('span', { style: 'width:20px;height:20px;border-radius:50%;background:#fff' }))

  const go = h('button', { class: 'wz-pbtn', type: 'button' }) as HTMLButtonElement
  go.addEventListener('click', async () => {
    err.hidden = true
    if (method === 'pin') {
      if (!pinShape(pinA.value)) { err.textContent = 'Use six digits.'; err.hidden = false; return pinA.focus() }
      if (pinA.value !== pinB.value) { err.textContent = 'The two PINs do not match.'; err.hidden = false; return pinB.focus() }
    }
    go.setAttribute('disabled', '')
    try {
      if (method === 'pin') await pass.setPin(pinA.value)
      await pass.setSetting('autoLockMin', stay)
      await pass.setSetting('lockOnSleep', sleep)
    } catch (e) {
      const m = e instanceof Error ? e.message : String(e)
      err.textContent = /pin_invalid/.test(m) ? 'That PIN is too easy to guess. Pick another six digits.' : m || 'Could not save this.'
      err.hidden = false; go.removeAttribute('disabled'); return
    }
    w.summary.unlock = unlockSummary(method, stay, win)
    w.next()
  })

  const sheet = () => h('div', { class: 'wz-vis' },
    h('div', { 'aria-hidden': 'true', style: 'width:270px;padding:22px 22px 18px;border-radius:28px;background:var(--surface-lift);box-shadow:var(--elev-card);display:flex;flex-direction:column;align-items:center;gap:12px;text-align:center' },
      h('div', { style: 'width:56px;height:56px;border-radius:14px;background:var(--jewel);color:var(--on-jewel);display:grid;place-items:center;font-weight:700;font-size:30px' }, 'b'),
      h('b', { style: 'font-size:13px;line-height:1.35' }, win ? 'Verify your identity to unlock Beebeeb Pass.' : 'Touch ID or enter your password to unlock Beebeeb Pass.'),
      h('span', { style: 'color:var(--ink-2)' }, icon('fingerprint', 44)),
      h('small', { style: 'color:var(--ink-3)' }, bio),
      h('div', { style: 'width:100%;padding:7px;border-radius:8px;background:var(--cp-bg);font-size:12.5px' }, win ? 'Use PIN...' : 'Use Password...'),
      h('div', { style: 'width:100%;padding:7px;border-radius:8px;background:var(--cp-bg);font-size:12.5px' }, 'Cancel')),
    h('p', { class: 'wz-why', style: 'text-align:center;max-width:30ch' }, 'This is the prompt ' + (win ? 'Windows' : 'macOS') + ' shows. Beebeeb Pass never sees your fingerprint.'))

  function draw(): void {
    pinA.value = method === 'pin' ? pinA.value : ''
    go.textContent = method === 'bio' ? 'Turn on ' + bio : 'Set PIN'
    main.replaceChildren(
      h('div', { class: 'wz-cl' }, h('div', {},
        h('h1', {}, 'Choose how you unlock.'), h('p', { class: 'wz-lead' }, 'You should not type your password all day.'),
        h('div', { role: 'radiogroup', 'aria-label': 'Unlock method' },
          optCard('bio', 'fingerprint', bio, win ? 'Your face, fingerprint or PIN through Windows Hello.' : 'Or your Mac password. On Windows this is Windows Hello.', recommended(paired) === 'bio'),
          optCard('pin', 'lock', 'PIN', 'Six digits. Five wrong tries and Pass asks for your password.', recommended(paired) === 'pin')),
        ...(method === 'pin' ? [h('div', { class: 'wz-fields', style: 'margin-bottom:14px' }, field('New PIN', pinA), field('Repeat the PIN', pinB))] : []),
        h('div', { class: 'wz-codelab', style: 'margin:6px 0 8px' }, 'Stay unlocked for'), seg,
        h('div', { style: 'display:flex;align-items:center;gap:16px' },
          h('div', { style: 'flex:1' }, h('b', { style: 'font-size:14.5px' }, 'Lock when the ' + (win ? 'computer' : 'Mac') + ' sleeps'),
            h('div', { class: 'd2', style: 'font-size:13px;color:var(--ink-3)' }, 'Recommended on laptops you carry around.')), toggle),
        err,
        h('div', { class: 'wz-acts' }, go, h('button', { class: 'wz-ghost', type: 'button', onclick: () => w.back() }, 'Back')))),
      ...(method === 'bio' ? [sheet()] : []))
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
