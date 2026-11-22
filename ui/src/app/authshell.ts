import { t } from '../i18n.ts'
import { h, icon, lockup } from './dom.ts'

/** The auth frame (PM-A02/A03, PI-A02): a page-coloured side panel with lockup, tagline and three notes, and a centred
 *  344px column. Under 720px the panel shrinks to the lockup. `back` draws a left-aligned link above the content. */
export function authShell(main: Node[], opts: { back?: { label: string; onClick: () => void } } = {}): HTMLElement {
  const back = opts.back
    ? h('button', { class: 'link authshell-back', type: 'button', onclick: () => opts.back!.onClick() }, icon('back', 14), opts.back.label)
    : undefined
  return h('div', { class: 'authshell' },
    h('aside', { class: 'authshell-side' },
      h('div', {}, lockup({ size: 26 }), h('p', { class: 'authshell-tagline' }, t('auth.tagline'))),
      h('div', { class: 'authshell-notes' },
        h('div', {}, icon('lock', 16), t('auth.note.local')),
        h('div', {}, icon('users', 16), t('auth.note.account')),
        h('div', {}, icon('globe', 16), t('auth.note.eu')))),
    h('main', { class: 'authshell-main' }, h('div', { class: 'auth' }, ...(back ? [back] : []), ...main)))
}
