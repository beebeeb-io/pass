// Wizard step 3 (optional): find Pass desktop, pair with the code to compare, or skip.
// The pairing runs over the existing desktopPairStart / desktopPairConfirm / desktopPairCancel; the code is made in wasm.
import { h, icon } from '../../../ui/src/app/dom.ts'
import type { DesktopStatus } from '../../../ui/src/pass/types.ts'
import type { WizardCtx } from './index.ts'
import { bioName, isLinux } from '../platform.ts'

const DOWNLOAD = 'https://beebeeb.io/pass'

export const platformName = (ua = typeof navigator === 'undefined' ? '' : navigator.userAgent): 'Mac' | 'Windows' | 'Linux' =>
  /Mac/i.test(ua) ? 'Mac' : /Win/i.test(ua) ? 'Windows' : 'Linux'

/** The code as the frame draws it: digits apart, easy to read out. */
export const spaced = (code: string): string[] => [...code.replace(/\s+/g, '')]

export type Found = 'found' | 'not-found'
/** The desktop app counts as found when the native host answers and the app is running. */
export const foundState = (s: DesktopStatus | undefined): Found => (s && s.host && s.app !== 'closed' ? 'found' : 'not-found')

const opt = (ic: string, title: string, sub: string, color?: string) =>
  h('div', { class: 'wz-opt' }, h('span', { class: 'ico' + (color ? ' ok' : '') }, icon(ic, 20)), h('div', { class: 'col' }, h('b', {}, title), h('div', { class: 'd2' }, sub)))

function model(os: string): HTMLElement {
  return h('div', { class: 'wz-vis' }, h('div', { class: 'wz-flow narrow' },
    opt('globe', 'Browser extension', 'Fills, suggests, saves'),
    h('span', { class: 'wz-tag' }, icon('lock', 12), 'Encrypted channel'),
    opt('laptop', 'Pass for ' + os, (isLinux() ? 'Unlock together' : bioName()) + ', offline vault, sync')))
}

export function step(w: WizardCtx): HTMLElement {
  const { pass } = w
  const os = platformName()
  const main = h('div', { class: 'wz-split' })
  let started = false
  const cancel = () => { if (started) { started = false; void pass.desktopPairCancel?.().catch(() => {}) } }
  const skip = () => { cancel(); w.summary.desktop = 'skipped'; w.skip() }
  const column = (...kids: Node[]) => h('div', { class: 'wz-cl' }, h('div', {},
    h('h1', {}, 'Pair with the Pass desktop app.'), h('p', { class: 'wz-lead' }, 'Optional, but it makes everything quicker.'), ...kids))
  const why = h('p', { class: 'wz-why' }, 'With the app paired, the extension unlocks ' + (isLinux() ? 'together with it' : 'with ' + bioName()) + ", works offline, and you don't type your password in the browser to unlock. Skip it and pair later in Settings.")
  const draw = (...kids: Node[]) => main.replaceChildren(column(...kids), model(os))
  const skipBtn = () => h('button', { class: 'wz-ghost', type: 'button', onclick: skip }, 'Skip for now')
  const backBtn = () => h('button', { class: 'wz-ghost', type: 'button', onclick: () => { cancel(); w.back() } }, 'Back')

  async function look(): Promise<void> {
    draw(h('p', { class: 'wz-note', role: 'status' }, 'Looking for Pass desktop...'))
    let st: DesktopStatus | undefined
    try { st = await pass.desktopStatus?.() } catch { st = undefined }
    if (foundState(st) === 'not-found') return missing()
    let who = ''
    try { who = await pass.email() } catch { /* signed-out text is dropped */ }
    await offer(st!, who)
  }

  function missing(): void {
    draw(opt('laptop', 'Pass desktop not found', 'Install Pass for ' + os + ' and open it, then check again.'),
      why,
      h('div', { class: 'wz-acts' },
        h('button', { class: 'wz-pbtn', type: 'button', onclick: () => void look() }, 'Check again'),
        h('a', { class: 'wz-ghost', href: DOWNLOAD, target: '_blank', rel: 'noopener noreferrer' }, 'Get Pass for ' + os), skipBtn()))
  }

  async function offer(st: DesktopStatus, who: string): Promise<void> {
    const foundCard = opt('check', 'Beebeeb Pass for ' + os + ' found', who ? 'Signed in as ' + who : 'Open it and sign in to pair', 'var(--ok)')
    if (st.paired) {
      draw(foundCard, h('p', { class: 'wz-note', role: 'status' }, 'This browser is already paired.'), why,
        h('div', { class: 'wz-acts' }, h('button', { class: 'wz-pbtn', type: 'button', onclick: () => { w.summary.desktop = 'paired'; w.next() } }, 'Continue'), backBtn()))
      return
    }
    let code: string
    try { code = (await pass.desktopPairStart!()).code; started = true } catch (e) { return failed(foundCard, (e as Error).message) }
    const err = h('div', { class: 'wz-err', role: 'alert', hidden: true })
    const pair = h('button', { class: 'wz-pbtn', type: 'button' }, 'Pair this browser')
    pair.addEventListener('click', async () => {
      pair.setAttribute('disabled', ''); err.hidden = true
      try {
        const r = await pass.desktopPairConfirm!()
        started = false
        if (r === 'paired') { w.summary.desktop = 'paired'; return w.next() }
        err.textContent = 'The desktop app refused. Check the codes and try again.'
      } catch (e) { err.textContent = (e as Error).message || 'Pairing did not finish.' }
      err.hidden = false; pair.removeAttribute('disabled')
    })
    draw(foundCard,
      h('div', { class: 'wz-codelab' }, 'Check this code matches the one in the desktop app'),
      h('div', { class: 'wz-code', 'aria-label': 'Pairing code ' + spaced(code).join(' ') }, spaced(code).join(' ')),
      err, why, h('div', { class: 'wz-acts' }, pair, skipBtn()))
  }

  function failed(foundCard: HTMLElement, msg: string): void {
    draw(foundCard, h('div', { class: 'wz-err', role: 'alert' }, msg || 'Could not start pairing.'), why,
      h('div', { class: 'wz-acts' }, h('button', { class: 'wz-pbtn', type: 'button', onclick: () => void look() }, 'Try again'), skipBtn()))
  }

  void look()
  return main
}
