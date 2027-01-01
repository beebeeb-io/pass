// Pass on the other devices: the quiet card in an empty web vault on a computer, and the same two links in Settings.
// Plain links only: no picture or script from another server.
import { t } from '../i18n.ts'
import { h, icon } from './dom.ts'

export const APP_STORE_URL = 'https://apps.apple.com/app/id6840894007'
export const DOWNLOAD_URL = 'https://beebeeb.io/download'

/** This device is a computer (not a phone or tablet). */
export function onComputer(): boolean {
  const ua = typeof navigator === 'undefined' ? '' : navigator.userAgent
  return !/Mobi|Android|iPhone|iPad|iPod|Tablet/i.test(ua)
}

function link(href: string, label: string): HTMLAnchorElement {
  return h('a', { class: 'apps-link', href, target: '_blank', rel: 'noopener noreferrer' }, label)
}

/** The two rows for Settings, under "Pass on your other devices": iPhone and iPad, Mac and Windows. Always shown. */
export function appsRows(): HTMLElement[] {
  const row = (ic: string, title: string, l: HTMLAnchorElement) =>
    h('div', { class: 'set-row' }, icon(ic, 18),
      h('div', { class: 'txt' }, h('span', { class: 't' }, title)),
      h('div', { class: 'ctl' }, l))
  return [
    row('smartphone', t('apps.ios'), link(APP_STORE_URL, t('apps.ios.open'))),
    row('laptop', t('apps.desktop'), link(DOWNLOAD_URL, t('apps.desktop.download'))),
  ]
}

/** The quiet card under the two buttons of an empty web vault on a computer. */
export function appsCard(): HTMLElement {
  const row = (ic: string, title: string, l: HTMLAnchorElement) => h('div', { class: 'apps-row' }, icon(ic, 18), title, l)
  return h('section', { class: 'apps-card' }, h('h3', {}, t('apps.title')),
    row('smartphone', t('apps.ios'), link(APP_STORE_URL, t('apps.ios.open'))),
    row('laptop', t('apps.desktop'), link(DOWNLOAD_URL, t('apps.desktop.download'))))
}
