import { plainError } from '../../../ui/src/pass/core.ts'
import { t } from '../../../ui/src/i18n.ts'
import type { LockInfo } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, icon, lockup, show, markBad, openVaultTab, errText } from './common.ts'
import { authForm } from './auth.ts'
import { render } from './router.ts'

/** "Unlock with Beebeeb Pass desktop" when paired and the app answers; empty when the worker has no such op. */
export async function desktopButton(): Promise<Node[]> {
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
export async function unlockScreen(usePassword = false): Promise<void> {
  if (await pass.needsPhrase()) return phraseScreen()
  const info = await pass.lockInfo().catch((): LockInfo => ({ pin: false, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false }))
  const email = await pass.email()
  const dk = info.sessionEnded ? [] : await desktopButton()
  const out = (...n: Node[]) => show(h('div', { class: 'lockscreen' }, lockup(),
    h('h1', {}, 'Pass is locked'), ...dk, ...n),
    h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Use another account'))
  const openPass = () => h('button', { class: 'alt', type: 'button', onclick: () => openVaultTab() }, icon('lock', 16), 'Open Pass')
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
export function phraseScreen() {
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


/** The locked screen. */
export async function screen(_root: HTMLElement, _v: PopupView): Promise<void> {
  return unlockScreen()
}
