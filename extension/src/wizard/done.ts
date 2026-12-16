// Wizard step 8 (Done): what is on and what was skipped, from the summary the earlier steps filled in, and Open Pass.
import { h, icon } from '../../../ui/src/app/dom.ts'
import type { WizardCtx, WizardSummary } from './index.ts'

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
  else out.push({ on: false, text: 'Import', note: 'Import any time from Settings' })
  return out
}

export function step(w: WizardCtx): HTMLElement {
  const lines = doneLines(w.summary).map((l) => h('div', { style: 'display:flex;align-items:center;gap:14px;font-size:15px;margin-bottom:12px' },
    h('span', { style: 'width:24px;height:24px;border-radius:50%;display:grid;place-items:center;flex:none;background:' + (l.on ? 'color-mix(in oklch, var(--ok) 14%, transparent);color:var(--ok)' : 'var(--cp-bg);color:var(--ink-3)') }, icon(l.on ? 'check' : 'chevron-right', 13)),
    h('span', { style: 'flex:1' }, l.text), ...(l.note ? [h('span', { style: 'font-size:12.5px;color:var(--ink-3)' }, l.note)] : [])))
  const open = () => { location.href = location.pathname }
  return h('div', { class: 'wz-split' }, h('div', { class: 'wz-cl' }, h('div', {},
    h('h1', {}, 'You are set.'), h('p', { class: 'wz-lead' }, 'Open Pass on any login page. It already knows which logins fit.'),
    ...lines,
    h('p', { class: 'wz-why' }, 'Press Ctrl+Shift+L to open Pass from the keyboard. Everything here can be changed in Settings.'),
    h('div', { class: 'wz-acts' }, h('button', { class: 'wz-pbtn', type: 'button', onclick: open }, 'Open Pass')))))
}
