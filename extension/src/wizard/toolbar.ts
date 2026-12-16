// Wizard step 5 (Toolbar): how to pin the icon. In Chrome the step ticks itself: chrome.action.getUserSettings().isOnToolbar is polled
// while the step is open. Firefox has no such call, so the person says "I pinned it" or skips.
import { h, icon } from '../../../ui/src/app/dom.ts'
import type { WizardCtx } from './index.ts'

type ActionApi = { getUserSettings?: () => Promise<{ isOnToolbar?: boolean }> }
/** True when Chrome says the icon is on the toolbar; false on any other answer or when the call does not exist (Firefox). */
export async function onToolbar(action: ActionApi | undefined = typeof chrome === 'undefined' ? undefined : (chrome.action as ActionApi | undefined)): Promise<boolean> {
  try { return (await action?.getUserSettings?.())?.isOnToolbar === true } catch { return false }
}
export const POLL_MS = 1000

export function step(w: WizardCtx): HTMLElement {
  const main = h('div', { class: 'wz-split' })
  const key = (s: string) => h('kbd', { style: 'font:11.5px var(--mono);padding:2px 7px;border-radius:6px;background:var(--cp-bg);box-shadow:var(--cp-sh)' }, s)
  const row = (n: number, ...kids: (Node | string)[]) => h('div', { style: 'display:flex;gap:14px;align-items:center;font-size:15px;margin-bottom:14px' },
    h('i', { style: 'width:24px;height:24px;border-radius:50%;display:grid;place-items:center;font:500 11.5px var(--mono);font-style:normal;background:var(--cp-bg);color:var(--ink-3);flex:none' }, String(n)), h('span', {}, ...kids))
  const note = h('p', { class: 'wz-note', role: 'status', hidden: true, style: 'color:var(--ok)' }, 'Pinned. We noticed.')
  const yes = h('button', { class: 'wz-pbtn', type: 'button' }, 'I pinned it') as HTMLButtonElement
  let timer: ReturnType<typeof setInterval> | undefined
  const stop = () => { if (timer !== undefined) { clearInterval(timer); timer = undefined } }
  const pinned = () => { stop(); w.summary.toolbar = 'pinned'; w.next() }
  yes.addEventListener('click', pinned)
  const ticked = () => { stop(); w.summary.toolbar = 'pinned'; note.hidden = false; yes.textContent = 'Continue' }

  const tick = async () => { if (await onToolbar()) ticked() }
  void tick()
  timer = setInterval(() => { if (!main.isConnected) return stop(); void tick() }, POLL_MS)

  const pic = h('div', { class: 'wz-vis', 'aria-hidden': 'true' },
    h('div', { style: 'width:400px;border-radius:14px;background:var(--surface-lift);box-shadow:var(--elev-card);padding:14px;display:flex;flex-direction:column;gap:10px' },
      h('div', { style: 'display:flex;justify-content:flex-end;gap:12px;color:var(--ink-3)' }, icon('star', 16), h('span', { style: 'color:var(--amber)' }, icon('all', 16))),
      h('small', { style: 'color:var(--ink-3)' }, 'Extensions'),
      h('div', { style: 'display:flex;align-items:center;gap:10px;font-size:14px;padding:6px 0' }, h('span', { style: 'width:28px;height:28px;border-radius:8px;background:var(--jewel);color:var(--on-jewel);display:grid;place-items:center;font-weight:700' }, 'b'),
        h('span', { style: 'flex:1' }, 'Beebeeb Pass'), h('span', { style: 'color:var(--amber)' }, icon('star', 18)))),
    h('p', { class: 'wz-why', style: 'text-align:center' }, 'Click the pin next to Beebeeb Pass.'))

  main.replaceChildren(h('div', { class: 'wz-cl' }, h('div', {},
    h('h1', {}, 'Pin Pass to your toolbar.'), h('p', { class: 'wz-lead' }, 'One click from every page.'),
    row(1, 'Click the puzzle icon in the toolbar'), row(2, 'Click the pin next to Beebeeb Pass'),
    row(3, 'Or press ', key('Ctrl'), ' ', key('Shift'), ' ', key('L'), ' any time'),
    h('p', { class: 'wz-why' }, 'Browsers hide new extensions in a menu. Pinning puts the Beebeeb icon next to the address bar. We notice when you have done it.'),
    note,
    h('div', { class: 'wz-acts' }, yes, h('button', { class: 'wz-ghost', type: 'button', onclick: () => { stop(); w.summary.toolbar = 'skipped'; w.skip() } }, 'Skip')))), pic)
  return main
}
