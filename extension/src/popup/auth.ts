import { plainError } from '../../../ui/src/pass/core.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, lockup, show, markBad } from './common.ts'
import { render } from './router.ts'

export function authForm(kind: 'sign-in' | 'unlock', email: string, sessionEnded = false) {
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

export const betaPill = () => h('span', { class: 'beta-pill' }, 'Beta')
export async function notEnabledScreen() {
  const email = await pass.email().catch(() => '')
  show(lockup(), h('div', { class: 'not-enabled' },
    h('div', { class: 'title-row' }, h('h1', {}, 'Pass isn\'t enabled for your account yet'), betaPill()),
    h('p', { class: 'sub' }, 'Beebeeb Pass is in a closed beta. We turn it on for accounts one by one.'),
    ...(email ? [h('p', { class: 'sub email' }, email)] : []),
    h('button', { class: 'primary', type: 'button', onclick: () => void render() }, 'Check again'),
    h('button', { class: 'link', type: 'button', onclick: async () => { await pass.signOut(); await render() } }, 'Sign out')))
}

export async function signInScreen() {
  show(lockup(), h('div', { class: 'title-row' }, h('h1', {}, 'Sign in to Pass'), betaPill()), h('p', { class: 'sub' }, 'One Beebeeb account for Drive, Pass, VPN, Chat and Mail.'),
    authForm('sign-in', await pass.email()))
}

export function secondFactorScreen() {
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


/** The API said 401: the session was revoked elsewhere. Same screen as a known-ended session, never the raw body. */
export async function sessionEndedScreen() {
  const email = await pass.email().catch(() => '')
  show(h('div', { class: 'lockscreen' }, lockup(), h('h1', {}, 'Pass is locked'),
    h('p', { class: 'sub' }, 'Your session ended. Enter your password to sign in again.'), authForm('unlock', email, true)),
    h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Use another account'))
}

/** The sign-in family of screens: signed out, not enabled, second factor, session ended. */
export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  if (v.screen === 'list') return signInScreen()
}
