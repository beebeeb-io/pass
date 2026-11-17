// Stub (task 32): replaced by this module's own task.
import { h } from './dom.ts'
import type { Ctx, Panel } from './ctx.ts'
import { t } from '../i18n.ts'

export function sendPanel(_ctx: Ctx, _panel?: Panel): HTMLElement {
  return h('div', { class: 'stub' }, t('send.title'))
}

export async function sendViewer(root: HTMLElement, _key: string): Promise<void> { root.replaceChildren(h('div', { class: 'stub' }, t('send.title'))) }
