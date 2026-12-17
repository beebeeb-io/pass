import { viewOf } from '../../../ui/src/list.ts'
import type { PopupView } from '../popup-state.ts'
import { init, pass, app, st, show, lockup, errorView, isAuthDead, settle, mark, lockBtn } from './common.ts'
import { vaultScreen, readListCache, clearListCache, dropListCache, installHome } from './home.ts'
import { unlockScreen } from './lock.ts'
import { signInScreen, notEnabledScreen, sessionEndedScreen } from './auth.ts'
import { screen as itemScreenFor } from './item.ts'
import { screen as editScreenFor } from './edit.ts'
import { screen as generatorScreenFor } from './generator.ts'

/** The core's state() grows 'not-enabled' with ui 04; compare as a string so this file does not depend on the order of merges. */
export const isNotEnabled = async () => ((await pass.state().catch(() => '')) as string) === 'not-enabled'
/** For catch sites: when the failure is Pass being off for this account, show that screen instead of the raw error. */
export async function notEnabledInstead(): Promise<boolean> {
  if (!(await isNotEnabled())) return false
  await render()
  return true
}

/** Show the screen a PopupView names (the list is the router's own fall-back). */
export async function go(v: PopupView): Promise<void> {
  st.onEsc = undefined
  if (v.screen === 'item') return itemScreenFor(app, v)
  if (v.screen === 'new' || v.screen === 'edit') return editScreenFor(app, v)
  if (v.screen === 'generator') return generatorScreenFor(app, v)
  return render()
}

export async function render() {
  st.onEsc = undefined
  // Asked at once, in parallel with the storage read: the cache paints without waiting for the worker (see Early).
  const askState = settle(pass.state())
  const cacheP = readListCache()
  // The cache names every item: it is painted only once the worker has said the vault is unlocked.
  const first = await askState
  const cache = first.ok && first.v === 'unlocked' ? await cacheP : undefined
  if (cache) { await vaultScreen({ cache, state: askState, email: settle(pass.email()) }); return }
  const sr = await askState
  if (!sr.ok) throw sr.e
  const s = sr.v
  mark('state')
  if (s !== 'unlocked') clearListCache()
  if (s === 'signed-out') await signInScreen()
  else if ((s as string) === 'not-enabled') await notEnabledScreen()
  else if (s === 'locked') await unlockScreen()
  else await vaultScreen()
}

/** Re-read the open item after a vault change, keeping scroll and revealed fields; gone or trashed: fresh list. */
async function refreshDetail() {
  const d = st.openDetail
  if (!d) return
  const next = (await pass.items(d.vaultId)).find((x) => x.id === d.id)
  if (st.openDetail !== d) return // the user moved on meanwhile
  if (!next || viewOf(next.item) !== 'active') return render()
  d.refresh(next)
}

/** The popup's one start: render, and on a failure the matching screen. */
export function boot() {
  init()
  installHome()
  // Another device changed a vault: re-render, only while the plain list is shown (never over a form or a sign-in).
  chrome.runtime.onMessage?.addListener((m, sender) => {
    if (sender.id !== chrome.runtime.id || m?.t !== 'bb-vault-changed') return false
    if (st.openDetail && app.querySelector('.detail')) void refreshDetail().catch(() => undefined)
    else if (!st.onEsc && app.querySelector('.search')) void render().catch(() => undefined)
    return false
  })
  // Lock now: Ctrl+Shift+L, as the menu says.
  document.addEventListener?.('keydown', (e) => {
    if (e.ctrlKey && e.shiftKey && e.key?.toLowerCase() === 'l') { e.preventDefault(); void dropListCache().then(() => pass.lock()).then(() => dropListCache()).then(() => render()) }
  })

  render().catch(async (e) => { if (await notEnabledInstead().catch(() => false)) return; if (isAuthDead(e)) return sessionEndedScreen(); show(lockup(), errorView(String(e))) })
}
