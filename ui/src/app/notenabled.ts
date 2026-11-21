// The account is signed in but Pass is off for it (closed beta): one screen instead of a generic error.
import { t } from '../i18n.ts'
import type { PassApi } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { authShell } from './authshell.ts'
import { h } from './dom.ts'
import { callout } from './ui.ts'

/** Only an answer other than not-enabled leaves the screen; a failed or refused re-ask keeps it. */
export function leavesNotEnabled(state: string | undefined): boolean {
  return state !== undefined && state !== 'not-enabled'
}

/** "Check again" asks the server for the account's products once more, then re-renders; Sign out wipes and re-renders. */
export function notEnabledScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, render: () => Promise<void>): void {
  const who = h('p', { class: 'notenabled-who', 'data-testid': 'notenabled-email' })
  const still = h('div', { class: 'notenabled-still', role: 'status', hidden: true }, t('notenabled.still'))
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
  root.replaceChildren(authShell([
    h('h1', { class: 'notenabled-title' }, t('notenabled.title')),
    callout({ tone: 'info', icon: 'shield', title: t('notenabled.callout'), body: t('notenabled.sub') }),
    still,
    h('div', { class: 'notenabled-acts' }, check, out),
    h('button', { class: 'link notenabled-account', type: 'button', onclick: () => window.open(opts.accountUrl, '_blank', 'noopener,noreferrer') }, t('notenabled.account.link')),
    who,
  ]))
  void pass.email().then((e) => { if (e) who.textContent = t('notenabled.account', { email: e }) }, () => {})
}
