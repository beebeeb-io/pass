// The app entry: pure UI over a PassApi, no chrome.* calls, so the extension's vault tab and the web vault mount the
// same code with their own PassApi. Host-only things (opening tabs, storage) belong to the host's entry and adapter.
import type { PassApi } from '../pass.ts'
import { accountPanel } from './account.ts'
import { authScreen } from './auth.ts'
import type { AppOptions, Ctx, Panel } from './ctx.ts'
import { h, lockup } from './dom.ts'
import { editPanel } from './editor.ts'
import { emergencyPanel } from './emergency.ts'
import { exportPanel } from './export.ts'
import { generatorPanel } from './generator.ts'
import { healthPanel } from './health.ts'
import { historyPanel } from './history.ts'
import { importPanel } from './import.ts'
import { itemPanel } from './item.ts'
import { itemlistPanel } from './itemlist.ts'
import { approvePanel, linkScreen } from './link.ts'
import { clearPinTries, lockScreen } from './lockscreen.ts'
import { onboard } from './onboard.ts'
import { passwordPanel } from './password.ts'
import { sendPanel } from './send.ts'
import { settingsPanel } from './settings.ts'
import { sharePanel, sharedPanel } from './share.ts'
import { vaultApp } from './shell.ts'
import { travelPanel } from './travel.ts'
import { closeOverlays } from './ui.ts'

export type { AppOptions } from './ctx.ts'

export { linkScreen }

type PanelOf<K extends Panel['k']> = Extract<Panel, { k: K }>
/** Every Panel kind routes to its module through this table; the shell draws `PANELS[p.k]`. */
export const PANELS: { [K in Panel['k']]: (ctx: Ctx, p: PanelOf<K>) => HTMLElement } = {
  item: (ctx) => { const r = ctx.rows.find((x) => x.id === ctx.sel); return r ? itemPanel(ctx, r) : h('div', { class: 'empty' }) },
  edit: (ctx, p) => editPanel(ctx, p.row, p.type, p.draft),
  generator: (ctx) => generatorPanel(ctx),
  import: (ctx) => importPanel(ctx),
  settings: (ctx) => settingsPanel(ctx),
  list: (ctx, p) => itemlistPanel(ctx, p),
  history: (ctx, p) => historyPanel(ctx, p),
  share: (ctx, p) => sharePanel(ctx, p),
  shared: (ctx, p) => sharedPanel(ctx, p),
  send: (ctx, p) => sendPanel(ctx, p),
  emergency: (ctx, p) => emergencyPanel(ctx, p),
  travel: (ctx, p) => travelPanel(ctx, p),
  health: (ctx, p) => healthPanel(ctx, p),
  export: (ctx, p) => exportPanel(ctx, p),
  account: (ctx, p) => accountPanel(ctx, p),
  approve: (ctx, p) => approvePanel(ctx, p),
  password: (ctx) => passwordPanel(ctx),
}

export function mountApp(root: HTMLElement, pass: PassApi, opts: AppOptions): { render(): Promise<void> } {
  let stop: (() => void) | undefined
  async function render() {
    stop?.(); stop = undefined
    const s = await pass.state()
    // Emptied first: a dialog's close must find its panel gone and draw nothing.
    if (s !== 'unlocked') { root.replaceChildren(); closeOverlays() } else clearPinTries()
    if (s === 'signed-out') authScreen(root, pass, opts, 'sign-in', await pass.email(), render)
    else if (s === 'locked') {
      if (await pass.needsPhrase()) authScreen(root, pass, opts, 'phrase', await pass.email(), render)
      else lockScreen(root, pass, opts, render)
    }
    else if (await onboard(root, pass, opts, render)) { /* the step or card calls render when answered */ }
    else stop = await vaultApp(root, pass, opts, render)
  }
  render().catch((e) => root.replaceChildren(h('div', { class: 'auth' }, lockup(), h('div', { class: 'error' }, String(e)))))
  return { render }
}
