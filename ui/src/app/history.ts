// Stub (task 32): replaced by this module's own task.
import { h } from './dom.ts'
import type { Ctx, Panel } from './ctx.ts'
import { t } from '../i18n.ts'

export function historyPanel(_ctx: Ctx, _panel?: Panel): HTMLElement {
  return h('div', { class: 'stub' }, t('history.title'))
}
