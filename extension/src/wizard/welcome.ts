// Wizard step 1: welcome. One amber button; the popup drawn next to it is a picture, not the real list.
import { h, icon } from '../../../ui/src/app/dom.ts'
import type { WizardCtx } from './index.ts'

const ROWS: [string, string, string][] = [
  ['Tidewell staging', 'Added just now', '#0f766e'], ['github.com', 'guus@beebeeb.io', '#1a1714'], ['ah.nl', 'guus@beebeeb.io', '#00a0e2'],
  ['Hetzner Robot', 'guus', '#d50c2d'], ['Mattermost', 'guus@beebeeb.io', '#1e325c'],
]

export /** Brand colour by CSSOM: a style attribute is blocked by the extension CSP. */
function fav(t: string, c: string): HTMLElement {
  const e = h('span', { class: 'p-fav' }, t[0]!.toLowerCase())
  e.style.background = c
  return e
}

export function popPicture(): HTMLElement {
  const chip = (t: string, on = false) => h('span', { class: 'p-chip' + (on ? ' on' : '') }, t)
  return h('div', { class: 'wz-pop', 'aria-hidden': 'true' },
    h('div', { class: 'p-hd' }, h('span', { class: 'p-ib' }, icon('menu', 16)), h('b', {}, 'Personal'), icon('chevron-down', 12),
      h('span', { class: 'p-sp' }), h('span', { class: 'p-ib' }, icon('lock', 14)), h('span', { class: 'p-plus' }, icon('plus', 16))),
    h('div', { class: 'p-srch' }, icon('search', 14), h('span', {}, 'Search 1,243 items'), h('kbd', {}, '/')),
    h('div', { class: 'p-chips' }, chip('All', true), chip('Recent'), chip('Logins'), chip('Notes'), chip('Cards')),
    h('div', { class: 'p-sec' }, 'Recent'),
    h('div', { class: 'p-list' }, ...ROWS.map(([t, s, c]) => h('div', { class: 'p-row' },
      fav(t, c), h('div', {}, h('b', {}, t), h('small', {}, s))))))
}

export function step(w: WizardCtx): HTMLElement {
  return h('div', { class: 'wz-split' },
    h('div', { class: 'wz-cl' }, h('div', {},
      h('h1', {}, 'Your passwords, encrypted before they leave this browser.'),
      h('p', { class: 'wz-lead' }, 'Beebeeb Pass fills logins, two-factor codes and passkeys on every site, and nobody at Beebeeb can read them. Setup takes about two minutes.'),
      h('p', { class: 'wz-why' }, 'Hosted in Europe by Initlabs B.V. The client is open source, so you can check what it does.'),
      h('div', { class: 'wz-acts' }, h('button', { class: 'wz-pbtn', type: 'button', onclick: () => w.next() }, 'Get started')))),
    h('div', { class: 'wz-vis' }, popPicture()))
}
