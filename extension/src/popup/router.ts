import { askSignOut } from '../../../ui/src/app/signout.ts'
import { closeOverlays } from '../../../ui/src/app/ui.ts'
import { viewOf } from '../../../ui/src/list.ts'
import type { PopupView } from '../popup-state.ts'
import { init, pass, app, st, show, lockup, errorView, isAuthDead, settle, mark, lockBtn } from './common.ts'
import { vaultScreen, readListCache, clearListCache, dropListCache, installHome } from './home.ts'
import { unlockScreen, lockedByItself, cameToFront } from './lock.ts'
import { signInScreen, sessionEndedScreen } from './auth.ts'
import { screen as itemScreenFor } from './item.ts'
import { askKeyEntryOnOpen } from './key-entry.ts'
import { screen as editScreenFor } from './edit.ts'
import { screen as generatorScreenFor } from './generator.ts'
import { planOf } from '../plan.ts'
import { refreshPlan } from './ended.ts'

/** Show the screen a PopupView names (the list is the router's own fall-back). */
export async function go(v: PopupView): Promise<void> {
  st.onEsc = undefined
  if (v.screen === 'item') return itemScreenFor(app, v)
  if (v.screen === 'new' || v.screen === 'edit') return editScreenFor(app, v)
  if (v.screen === 'generator') return generatorScreenFor(app, v)
  return render()
}

/** Is an item being typed in an open vault tab? Only such a tab answers; the question never waits longer than this. */
const TYPING_WAIT_MS = 300
async function typingInTab(): Promise<boolean> {
  const asked = (async () => (await chrome.runtime.sendMessage({ t: 'bb-typing' })) === true)().catch(() => false) // no page listens
  return Promise.race([asked, new Promise<boolean>((ok) => setTimeout(() => ok(false), TYPING_WAIT_MS))])
}

/** Sign out, or use another account: only the button in the question does it.
 *  `openWords`: how to open the Beebeeb Pass entry with its confirm card; without it the question stays as today. */
export async function signOutAsked(openWords?: (vaultId: string, itemId: string) => void | Promise<void>): Promise<void> {
  if (!(await askSignOut(pass, openWords, typingInTab()))) return
  await pass.signOut()
  await render()
}

/** Open the entry on its confirm card (PE-G02); nothing is signed out. Back returns to the list. */
export async function openWordsOnSignOut(vaultId: string, itemId: string): Promise<void> {
  askKeyEntryOnOpen(vaultId, itemId)
  const account = st.vAccount || await pass.email().catch(() => '')
  await go({ account, screen: 'item', vaultId, itemId, at: Date.now() })
}

/** The page shows something of an open vault: a lock that came from elsewhere has to take it away (`watchLock`). */
let vaultOpen = false

export async function render() {
  st.onEsc = undefined
  // Asked at once, in parallel with the storage read: the cache paints without waiting for the worker (see Early).
  const askState = settle(pass.state())
  const askPlan = planOf(pass)
  const cacheP = readListCache()
  // The cache names every item: it is painted only once the worker has said the vault is unlocked.
  const first = await askState
  st.plan = await askPlan
  vaultOpen = first.ok && first.v === 'unlocked'
  if (vaultOpen) lockedByItself(false)
  const cache = first.ok && first.v === 'unlocked' ? await cacheP : undefined
  if (cache) { await vaultScreen({ cache, state: askState, email: settle(pass.email()) }); void refreshPlan().catch(() => undefined); return }
  const sr = await askState
  if (!sr.ok) throw sr.e
  const s = sr.v
  mark('state')
  if (s !== 'unlocked') {
    clearListCache()
    closeOverlays()
    document.querySelectorAll?.('body > .pop, body > .lk-offer-scrim').forEach((e) => e.remove())
  }
  if (s === 'signed-out') await signInScreen()
  else if (s === 'locked') await unlockScreen()
  else await vaultScreen()
  void refreshPlan().catch(() => undefined)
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

/** Auto-lock, the vault tab, the desktop app or another popup locked or signed out while this page stayed open (the larger window
 *  does): the lock screen or the sign-in takes its place. Asked every second, as the vault tab does; "state" is no activity. */
let asking = false
export async function watchLock(): Promise<void> {
  if (!vaultOpen || asking) return
  asking = true
  try { if ((await pass.state()) !== 'unlocked' && vaultOpen) { lockedByItself(true); await render() } } catch { /* the worker is waking: asked again */ } finally { asking = false }
}

/** The larger window stays open while someone works in it: typing and clicking there push the auto-lock out, as in the vault tab. */
const TOUCH_EVERY_MS = 30_000
let touchedAt = 0
function active(): void {
  if (!vaultOpen || Date.now() - touchedAt < TOUCH_EVERY_MS) return
  touchedAt = Date.now()
  void Promise.resolve(pass.touch()).catch(() => undefined)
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
  if (typeof location !== 'undefined' && location.hash === '#window') for (const ev of ['pointerdown', 'keydown']) document.addEventListener?.(ev, active, true)
  // Back in the popup: the plan may have changed (paid, or ended) while it was open behind another window.
  globalThis.addEventListener?.('focus', () => { cameToFront(); void refreshPlan().catch(() => undefined) })

  setInterval(() => void watchLock(), 1000)
  render().catch((e) => { if (isAuthDead(e)) return sessionEndedScreen(); show(lockup(), errorView(String(e))) })
}
