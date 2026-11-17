// Stub (task 32): replaced by this module's own task.
import type { PassApi } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { h } from './dom.ts'
import { t } from '../i18n.ts'

export function linkScreen(root: HTMLElement, _pass: PassApi, _opts: AppOptions, _done: () => Promise<void>): void {
  root.replaceChildren(h('div', { class: 'auth' }, t('link.title')))
}

export function approvePanel(_ctx: import('./ctx.ts').Ctx, _panel?: import('./ctx.ts').Panel): HTMLElement { return h('div', { class: 'stub' }, t('link.approve')) }
