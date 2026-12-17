import { t } from '../i18n.ts'
import { logoMark } from '../logo.ts'
import { h, icon } from './dom.ts'

/** The privacy model (frame 61): where the password goes, what is stored, who holds it. Drawn beside the sign-in form. */
export function privacyModel(): HTMLElement {
  const card = (ic: string, title: string, body: string) =>
    h('div', { class: 'authshell-pcard' }, h('span', { class: 'authshell-ptile', 'aria-hidden': 'true' }, icon(ic, 18)),
      h('div', {}, h('b', {}, title), h('p', {}, body)))
  const arrow = () => h('span', { class: 'authshell-parrow', 'aria-hidden': 'true' }, icon('chevron-down', 16))
  return h('aside', { class: 'authshell-privacy', 'aria-label': t('auth.privacy.browser') },
    card('laptop', t('auth.privacy.browser'), t('auth.privacy.browser.body')), arrow(),
    card('lock', t('auth.privacy.blob'), t('auth.privacy.blob.body')), arrow(),
    card('server', t('auth.privacy.eu'), t('auth.privacy.eu.body')))
}

/** The auth frame (frames 60/61 form style): one centred column with the brand row on top, on a soft ground. `privacy` draws
 *  the privacy model beside it (sign-in). `back` draws a left-aligned link above the content. Under 720px it is one column. */
export function authShell(main: Node[], opts: { back?: { label: string; onClick: () => void }; privacy?: boolean } = {}): HTMLElement {
  const back = opts.back
    ? h('button', { class: 'link authshell-back', type: 'button', onclick: () => opts.back!.onClick() }, icon('back', 14), opts.back.label)
    : undefined
  const brand = h('div', { class: 'authshell-brand' }, logoMark(26), h('span', {}, t('auth.brand')))
  return h('div', { class: 'authshell' },
    h('div', { class: 'authshell-stage' },
      h('main', { class: 'authshell-main' }, h('div', { class: 'auth' }, brand, ...(back ? [back] : []), ...main)),
      ...(opts.privacy ? [privacyModel()] : [])))
}
