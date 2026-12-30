// What the popup knows and says about the plan: the line above the list, the screen when Pass no longer syncs, and the plans page.
import { travelNow } from '../../../ui/src/app/travel.ts'
import { PLAN_LINE } from '../../../ui/src/pass/plan-state.ts'
import { PLANS_URL, planOf } from '../plan.ts'
import { pass, app, h, st, icon, openVaultTab, emptyState } from './common.ts'
import { render, signOutAsked } from './router.ts'

/** Reads the plan as it is known now (no request). True when it changed. */
export async function readPlan(): Promise<boolean> {
  const p = await planOf(pass)
  const changed = p !== st.plan
  st.plan = p
  return changed
}

let lastAsk = 0
/** Asks the server at most once in 30 s; draws the list again when the state changed and a plain screen is up. */
export async function refreshPlan(): Promise<void> {
  if (Date.now() - lastAsk < 30_000) return
  lastAsk = Date.now()
  const p = (await pass.plan(true))?.state ?? 'full'
  if (p === st.plan) return
  st.plan = p
  if (!st.onEsc && app?.querySelector?.('.search, .no-copy, .error-view')) await render()
}

const PLAN_MS = 3000
/** Asks the server now, for a page that depends on the answer. No answer in 3 seconds: what is known stays. */
export async function freshPlan(): Promise<void> {
  lastAsk = Date.now()
  const p = await Promise.race([pass.plan(true).then((x) => x?.state ?? 'full', () => undefined), new Promise<undefined>((ok) => setTimeout(() => ok(undefined), PLAN_MS))])
  if (p) st.plan = p
}

/** Opens the plans page. `keepPopup`: in a background tab, so the popup stays open (a form is on screen). */
export const openPlans = (keepPopup = false): void => {
  try {
    void chrome.tabs.create({ url: PLANS_URL, ...(keepPopup && (typeof location === 'undefined' || location.hash !== '#window') ? { active: false } : {}) })
  } catch { /* no tabs */ }
}

/** The line above the list while the plan has ended; empty when it is full. */
export function planLine(): HTMLElement[] {
  if (st.plan === 'full') return []
  return [h('div', { class: 'plan-line', role: 'status' },
    h('span', {}, PLAN_LINE[st.plan]),
    h('button', { class: 'link', type: 'button', onclick: () => openPlans() }, 'Choose a plan'))]
}

/** The popup without a copy: sync has ended; what is here stays, and can be exported. */
export function noCopy(): HTMLElement {
  const box = h('div', { class: 'no-copy' },
    emptyState('lock', 'Your plan has ended', 'Pass no longer syncs to this browser. Your passwords are kept. Choose a plan, or export everything.',
      h('button', { class: 'primary big', type: 'button', onclick: () => openPlans() }, 'Choose a plan'),
      h('button', { class: 'alt', type: 'button', onclick: () => openVaultTab() }, 'Export'),
      h('button', { class: 'link', type: 'button', onclick: () => void signOutAsked() }, 'Sign out')))
  void travelNow(pass).then((on) => {
    if (on !== true) return
    const row = h('div', { class: 'travel-row' },
      icon('plane', 16),
      h('span', {}, 'Travel mode is on, so some vaults are hidden.'),
      h('button', { class: 'link', type: 'button', onclick: () => openVaultTab() }, 'Turn off'))
    const p = box.querySelector?.('p')
    if (p?.parentNode) p.parentNode.insertBefore(row, p.nextSibling)
  }).catch(() => undefined)
  return box
}
