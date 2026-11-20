// The account is signed in but Pass is off for it (closed beta): one screen instead of a generic error.
import { t } from '../i18n.ts'
import type { PassApi } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { h, lockup } from './dom.ts'

/** The lockup with the "Beta" pill beside it (welcome, sign-in, first sign-up screen). */
export function betaLockup(): HTMLElement {
  const l = lockup()
  l.append(h('span', { class: 'beta-pill' }, t('notenabled.beta')))
  return l
}

/** Only an answer other than not-enabled leaves the screen; a failed or refused re-ask keeps it. */
export function leavesNotEnabled(state: string | undefined): boolean {
  return state !== undefined && state !== 'not-enabled'
}

/** "Check again" asks the server for the account's products once more, then re-renders; Sign out wipes and re-renders. */
export function notEnabledScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, render: () => Promise<void>): void {
  const who = h('p', { class: 'auth-hint', 'data-testid': 'notenabled-email' })
  const still = h('div', { class: 'auth-banner', role: 'status', hidden: true }, t('notenabled.still'))
  const check = h('button', { class: 'primary wide', type: 'button' }, t('notenabled.check'))
  const out = h('button', { class: 'wide', type: 'button' }, t('notenabled.signout'))
  check.addEventListener('click', async () => {
    check.setAttribute('disabled', '')
    check.textContent = t('notenabled.checking')
    still.setAttribute('hidden', '')
    try {
      if (leavesNotEnabled(await pass.state(true))) return void (await render())
    } catch { /* offline: stay here */ }
    check.removeAttribute('disabled')
    check.textContent = t('notenabled.check')
    still.removeAttribute('hidden')
  })
  out.addEventListener('click', async () => {
    out.setAttribute('disabled', '')
    try { await pass.signOut() } finally { await render() }
  })
  root.replaceChildren(h('div', { class: 'auth notenabled' }, betaLockup(),
    h('h1', {}, t('notenabled.title')), h('p', { class: 'sub' }, t('notenabled.sub')), who, still, check, out,
    h('a', { class: 'link', href: opts.accountUrl, target: '_blank', rel: 'noopener noreferrer' }, t('notenabled.account.link'))))
  void pass.email().then((e) => { if (e) who.textContent = t('notenabled.account', { email: e }) }, () => {})
}
