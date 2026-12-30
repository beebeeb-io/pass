// First-install wizard, in the vault tab (vault.html#welcome). The frame (step rail, resume note) lives here; each step file
// exports step(w) and draws only its own content. The step reached is kept in chrome.storage.local "wizard:step", so closing
// the tab and coming back resumes there (Interfaces "Wizard", task 30).
import type { PassApi } from '../../../ui/src/pass.ts'
import { h, icon } from '../../../ui/src/app/dom.ts'
import { logoMark } from '../../../ui/src/logo.ts'
import * as welcome from './welcome.ts'
import * as account from './account.ts'
import * as desktop from './desktop.ts'
import * as unlock from './unlock.ts'
import * as toolbar from './toolbar.ts'
import * as autofill from './autofill.ts'
import * as imp from './import.ts'
import * as done from './done.ts'

export const STORAGE_KEY = 'wizard:step'
export interface StepInfo { n: number; name: string; optional?: boolean }
export const STEPS: StepInfo[] = [
  { n: 1, name: 'Welcome' }, { n: 2, name: 'Your account' }, { n: 3, name: 'Desktop app', optional: true }, { n: 4, name: 'Unlock' },
  { n: 5, name: 'Toolbar' }, { n: 6, name: 'AutoFill' }, { n: 7, name: 'Import', optional: true }, { n: 8, name: 'Done' },
]
export const LAST = STEPS.length

/** What each step records for the Done step's summary. Steps 4-8 add their own entries (31, 40). */
export interface WizardSummary {
  account?: string
  desktop?: 'paired' | 'skipped'
  unlock?: string
  toolbar?: 'pinned' | 'skipped'
  autofill?: string
  /** How many items came in; 'here': none, because this vault had them already. */
  import?: number | 'here' | 'skipped'
}
export interface WizardCtx { pass: PassApi; next(): void; back(): void; skip(): void; summary: WizardSummary }

/** A stored value that is not a step number falls back to step 1. */
export const clampStep = (n: unknown): number => (typeof n === 'number' && Number.isInteger(n) ? Math.min(LAST, Math.max(1, n)) : 1)
export const resumeNote = (n: number): string => 'Close this tab and come back any time. Setup resumes at step ' + clampStep(n) + '.'

export interface StepStore { get(): Promise<unknown>; set(n: number): Promise<void> }
const chromeStore = (): StepStore => ({
  get: async () => (await chrome.storage.local.get(STORAGE_KEY))[STORAGE_KEY],
  set: (n) => chrome.storage.local.set({ [STORAGE_KEY]: n }),
})
let store: StepStore | undefined
/** Tests swap the store; the real one is chrome.storage.local. */
export const setStepStore = (s: StepStore | undefined): void => { store = s }
const stepStore = (): StepStore => store ?? chromeStore()

const FILES: Record<number, { step(w: WizardCtx): HTMLElement }> = { 1: welcome, 2: account, 3: desktop, 4: unlock, 5: toolbar, 6: autofill, 7: imp, 8: done }

function rail(cur: number): HTMLElement {
  const steps = STEPS.map((s) => {
    const dot = h('i', {}, s.n < cur ? icon('check', 13) : String(s.n))
    return h('div', { class: 'wz-step' + (s.n === cur ? ' cur' : s.n < cur ? ' done' : ''), 'aria-current': s.n === cur ? 'step' : false },
      dot, s.name, ...(s.optional ? [h('em', {}, 'optional')] : []))
  })
  return h('nav', { class: 'wz-rail', 'aria-label': 'Setup steps' },
    h('div', { class: 'wz-brand' }, logoMark(26), 'Beebeeb Pass'), ...steps,
    h('div', { class: 'wz-resume' }, resumeNote(cur)))
}

/** The step to open: the stored one, or 1 when there is none or the store fails. */
export async function loadStep(): Promise<number> {
  try { return clampStep(await stepStore().get()) } catch { return 1 }
}

/** "Run setup again": on from the step a closed setup reached, as every page promises; from the start when it was finished. */
export async function againStep(): Promise<number> {
  const n = await loadStep()
  return n === LAST ? 1 : n
}

export function mountWizard(root: HTMLElement, pass: PassApi, step?: number): void {
  const summary: WizardSummary = {}
  let cur = 1
  const go = (n: number): void => {
    cur = clampStep(n)
    void stepStore().set(cur).catch(() => {})
    const w: WizardCtx = {
      pass, summary,
      next: () => go(cur + 1), back: () => go(cur - 1),
      skip: () => go(cur + 1),
    }
    const main = h('main', { class: 'wz-body', id: 'wz-main', tabindex: '-1' }, FILES[cur]!.step(w))
    root.replaceChildren(h('div', { class: 'wz-root' }, rail(cur), main))
    document.title = 'Set up Beebeeb Pass'
  }
  // Past the account step in a new tab: the summary still names the account that is signed in.
  const resume = async (n: number): Promise<void> => {
    try { if (n > 2 && ['locked', 'unlocked'].includes(await pass.state())) summary.account = await pass.email() } catch { /* the summary says so */ }
    go(n)
  }
  if (step !== undefined && step <= 2) return go(step)
  void (step === undefined ? loadStep() : Promise.resolve(step)).then(resume)
}
