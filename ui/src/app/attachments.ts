// Stub (task 32): replaced by this module's own task.
import { h } from './dom.ts'
import type { Ctx } from './ctx.ts'
import type { ItemRow } from '../pass.ts'
import { t } from '../i18n.ts'

export function attachmentsList(_ctx: Ctx, _row: ItemRow): HTMLElement { return h('div', { class: 'stub' }, t('attachments.title')) }
