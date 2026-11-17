// The app entry: pure UI over a PassApi, no chrome.* calls, so the extension's vault tab and the web vault mount the
// same code with their own PassApi. Host-only things (opening tabs, storage) belong to the host's entry and adapter.
import type { PassApi } from '../pass.ts'
import { authScreen } from './auth.ts'
import type { AppOptions } from './ctx.ts'
import { h, lockup } from './dom.ts'
import { vaultApp } from './shell.ts'

export type { AppOptions } from './ctx.ts'

export function mountApp(root: HTMLElement, pass: PassApi, opts: AppOptions): { render(): Promise<void> } {
  let stop: (() => void) | undefined
  async function render() {
    stop?.(); stop = undefined
    const s = await pass.state()
    if (s === 'signed-out') authScreen(root, pass, opts, 'sign-in', await pass.email(), render)
    else if (s === 'locked') authScreen(root, pass, opts, (await pass.needsPhrase()) ? 'phrase' : 'unlock', await pass.email(), render)
    else stop = await vaultApp(root, pass, opts, render)
  }
  render().catch((e) => root.replaceChildren(h('div', { class: 'auth' }, lockup(), h('div', { class: 'error' }, String(e)))))
  return { render }
}
