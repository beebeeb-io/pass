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
  const key = (s: string) => h('kbd', { class: 'wz-kbd' }, s)
  const row = (n: number, ...kids: (Node | string)[]) => h('div', { class: 'wz-ins' }, h('i', {}, String(n)), h('span', {}, ...kids))
  const note = h('p', { class: 'wz-note wz-ok', role: 'status', hidden: true }, 'Pinned. We noticed.')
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
    h('div', { class: 'wz-tbm' },
      h('div', { class: 'tb-bar' }, h('span', { class: 'tb-ib' }, icon('star', 16)), h('span', { class: 'tb-ib on' }, icon('all', 16)), h('span', { class: 'tb-ib' }, '\u00b7\u00b7\u00b7')),
      h('div', { class: 'tb-body' }, h('small', {}, 'Extensions'),
        h('div', { class: 'tb-row sel' }, h('span', { class: 'tb-ico ub' }, 'x'), h('span', { class: 'tb-nm' }, 'uBlock Origin'), h('span', { class: 'tb-pin' }, icon('star', 16))),
        h('div', { class: 'tb-row' }, h('span', { class: 'tb-ico' }, 'b'), h('span', { class: 'tb-nm' }, 'Beebeeb Pass'), h('span', { class: 'tb-pin on' }, icon('star', 16))))),
    h('div', { class: 'wz-tb-arrow' }, '\u2191'),
    h('p', { class: 'wz-why wz-c' }, 'Click the pin next to Beebeeb Pass.'))

  main.replaceChildren(h('div', { class: 'wz-cl' }, h('div', {},
    h('h1', {}, 'Pin Pass to your toolbar.'), h('p', { class: 'wz-lead' }, 'One click from every page.'),
    row(1, 'Click the puzzle icon in the toolbar'), row(2, 'Click the pin next to Beebeeb Pass'),
    row(3, 'Or press ', key('Ctrl'), ' ', key('Shift'), ' ', key('L'), ' any time'),
    h('p', { class: 'wz-why' }, 'Browsers hide new extensions in a menu. Pinning puts the Beebeeb icon next to the address bar. We notice when you have done it.'),
    note,
    h('div', { class: 'wz-acts' }, yes, h('button', { class: 'wz-ghost', type: 'button', onclick: () => { stop(); w.summary.toolbar = 'skipped'; w.skip() } }, 'Skip')))), pic)
  return main
}
