// Wizard step 8 (Done): what is on and what was skipped, from the summary the earlier steps filled in, the reload line of
// The line about open pages, and Open Pass.
import { h, icon } from '../../../ui/src/app/dom.ts'
import { popPicture } from './welcome.ts'
import type { WizardCtx, WizardSummary } from './index.ts'

/** The line under the list, always. */
export const RELOAD_LINE = 'Pages that were already open need a reload once. After that Pass works there too.'

export interface DoneLine { on: boolean; text: string; note?: string }
/** One line per step, in the frame's order. A step that was not answered counts as skipped. */
export function doneLines(s: WizardSummary): DoneLine[] {
  const out: DoneLine[] = []
  out.push(s.account ? { on: true, text: 'Signed in as ' + s.account } : { on: false, text: 'Not signed in' })
  out.push(s.unlock ? { on: true, text: s.unlock } : { on: false, text: 'Unlock method', note: 'Set in Settings' })
  out.push(s.toolbar === 'pinned' ? { on: true, text: 'Pinned to the toolbar' } : { on: false, text: 'Toolbar', note: 'Pin it from the puzzle menu' })
  out.push(s.autofill ? { on: true, text: s.autofill } : { on: false, text: 'AutoFill', note: 'Set in Settings' })
  out.push(s.desktop === 'paired' ? { on: true, text: 'Desktop app paired' } : { on: false, text: 'Desktop app', note: 'Pair later in Settings' })
  if (typeof s.import === 'number') out.push({ on: true, text: s.import.toLocaleString('en-US') + (s.import === 1 ? ' item' : ' items') + ' imported' })
  else if (s.import === 'here') out.push({ on: true, text: 'The items in your file were already here' })
  else out.push({ on: false, text: 'Import', note: 'Import any time from Settings' })
  return out
}

export function step(w: WizardCtx): HTMLElement {
  const lines = doneLines(w.summary).map((l) => h('div', { class: 'wz-dl' },
    h('span', { class: 'wz-dot' + (l.on ? ' on' : '') }, icon(l.on ? 'check' : 'chevron-right', 13)),
    h('span', { class: 'tx' }, l.text), ...(l.note ? [h('span', { class: 'nt' }, l.note)] : [])))
  const open = () => { location.href = location.pathname }
  return h('div', { class: 'wz-split' }, h('div', { class: 'wz-cl' }, h('div', {},
    h('h1', {}, 'You are set.'), h('p', { class: 'wz-lead' }, 'Open Pass on any login page. It already knows which logins fit.'),
    ...lines,
    h('p', { class: 'wz-why wz-hint' }, RELOAD_LINE),
    h('p', { class: 'wz-why wz-last' }, 'Everything here can be changed in Settings.'),
    h('div', { class: 'wz-acts' }, h('button', { class: 'wz-pbtn', type: 'button', onclick: open }, 'Open Pass')))), h('div', { class: 'wz-vis' }, popPicture()))
}
