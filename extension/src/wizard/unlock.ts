// Wizard step 4 (Unlock): a stub for now; 31 fills it. Keeps the wizard walkable end to end.
import { h } from '../../../ui/src/app/dom.ts'
import type { WizardCtx } from './index.ts'

export function step(w: WizardCtx): HTMLElement {
  return h('div', { class: 'wz-cl' }, h('div', {},
    h('h1', {}, 'Unlock'),
    h('p', { class: 'wz-lead' }, 'This step is coming.'),
    h('div', { class: 'wz-acts' },
      h('button', { class: 'wz-ghost', type: 'button', onclick: () => w.back() }, 'Back'),
      h('button', { class: 'wz-pbtn', type: 'button', onclick: () => w.next() }, 'Continue'))))
}
