// Change-password panel. A stub until task 36 fills it (Look L2); registered in app.ts PANELS so the Panel kind routes.
import type { Ctx } from './ctx.ts'
import { h } from './dom.ts'

export function passwordPanel(_ctx: Ctx): HTMLElement {
  return h('div', { class: 'empty' })
}
