import type { PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { h, icon, lockup } from './dom.ts'

export type AuthKind = 'sign-in' | 'unlock' | 'phrase' | '2fa'

/** Sign-in, unlock, phrase and 2FA screens. `done` runs after a successful step (the app re-renders). */
export function authScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, kind: AuthKind, email: string, done: () => Promise<void>): void {
  void opts
  const fail = (e: unknown) => errMessage((e as Error).message) || (e as Error).message
  const err = h('div', { class: 'error', hidden: true })
  const inp = (attrs: Record<string, any>) => h('input', attrs)
  const em = inp({ type: 'email', autocomplete: 'username', value: email, readonly: kind === 'unlock' })
  const pw = inp({ type: 'password', autocomplete: 'current-password' })
  const phrase = h('textarea', { rows: '3', autocomplete: 'off', spellcheck: 'false' })
  const code = inp({ type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code' })
  const go = h('button', { class: 'primary', type: 'submit' }, kind === 'sign-in' ? 'Sign in' : kind === '2fa' ? 'Verify' : 'Unlock')
  const fields = kind === 'phrase' ? [h('label', {}, 'Recovery phrase', phrase), h('label', {}, 'Password', pw)]
    : kind === '2fa' ? [h('label', {}, 'Code', code)]
    : [h('label', {}, 'Email', em), h('label', {}, 'Password', pw)]
  const form = h('form', { class: 'auth-form' }, ...fields, err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      if (kind === 'phrase') await pass.unlockWithPhrase(phrase.value, pw.value)
      else if (kind === '2fa') await pass.verifySecondFactor(code.value.trim())
      else if ((await (kind === 'sign-in' ? pass.signIn(em.value.trim(), pw.value) : pass.unlock(pw.value))) === 'second_factor') return authScreen(root, pass, opts, '2fa', '', done)
      await done()
    } catch (e) {
      err.textContent = fail(e)
      err.removeAttribute('hidden')
      go.removeAttribute('disabled')
    }
  })
  const titles = { 'sign-in': 'Sign in', unlock: 'Pass is locked', phrase: 'Unlock this device', '2fa': 'Two-step check' }
  const subs = {
    'sign-in': 'Use your Beebeeb account. Same password, same recovery phrase.',
    unlock: 'Enter your password to unlock your vaults.',
    phrase: 'Enter your 12-word recovery phrase once. It is sealed on this device under your password, so later you only need the password.',
    '2fa': 'Enter the 6-digit code from your app, or a backup code.',
  }
  root.replaceChildren(h('div', { class: 'auth' }, lockup(),
    h('span', { class: 'locktile' }, icon('lock', 34)), h('h1', {}, titles[kind]), h('p', { class: 'sub' }, subs[kind]), form,
    ...(kind === 'sign-in' ? [] : [h('button', { class: 'link', onclick: async () => { await pass.signOut(); await done() } }, 'Use another account')])))
  ;(kind === 'phrase' ? phrase : kind === '2fa' ? code : kind === 'unlock' ? pw : em).focus()
}
