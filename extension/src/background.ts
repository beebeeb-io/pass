// Service worker: owns the one Pass session (wasm, in memory only), auto-lock, and the broker for the popup and
// the content script. Locking or stopping the worker drops the session; nothing secret is persisted.
import { Pass } from '../../ui/src/pass.ts'
import { chromeEnv, chromeKV, dropShare, forgetToken, KEEPALIVE_ALARM, legacy, LOCK_ALARM, signUpOpen } from './chrome-env.ts'
import { createBroker, isPopup } from './broker.ts'
import { createReadCache } from './worker-cache.ts'
import type { Host } from './broker.ts'
import { createDesktopPair } from './desktop-pair.ts'
import type { Port } from './desktop-pair.ts'
import { listenPasskeys } from './passkeys-bg.ts'
import { listenExternal } from './external.ts'
import { listenLive } from './live-bg.ts'
import { createHeartbeat } from './sw-wake.ts'
import { createSessionCheck } from './session-check.ts'
import type { PassCore } from '../../ui/src/pass/core.ts'
import { awaitsKey } from '../../ui/src/pass/auth.ts'
import { CLIP_ALARM, createClipClear, createOffscreenOps } from './clip-clear.ts'
import { createResume } from './resume.ts'
import { gate } from './resume-gate.ts'
import { createIdleLock } from './idle-lock.ts'
import { BROWSER_CLOSE_MIN } from '../../ui/src/pass/types.ts'
import { PLANS_URL } from './plan.ts'
import { clearSiteIcons } from '../../ui/src/app/icons.ts'
import { clearView } from './popup-state.ts'

const env = chromeEnv()
// "Stay unlocked for: Browser closes" (BROWSER_CLOSE_MIN): a browser restart must lock, so the resume record that survives a restart
// (chrome.storage.local) is never kept in that mode; the in-memory one still carries a suspended worker.
function browserCloseGuard<A extends { set(i: Record<string, unknown>): Promise<void>; remove(k: string | string[]): Promise<void> }>(disk: A): A {
  // A plain object, not Object.create(disk) + assign: Firefox's storage area takes the assignment on the area itself, so `get` called itself ("too much recursion", every popup request failed).
  return {
    set: async (i: Record<string, unknown>) => {
      if ((await livePass.autoLockMinutes().catch(() => 0)) === BROWSER_CLOSE_MIN) await disk.remove(Object.keys(i))
      else await disk.set(i)
    },
    get: (k: string | string[]) => (disk as unknown as { get(k: string | string[]): Promise<Record<string, unknown>> }).get(k),
    remove: (k: string | string[]) => disk.remove(k),
  } as unknown as A
}
const livePass = new Pass(env)
// Every sign-out (popup, vault tab, desktop app), also one that failed half way: the popup forgets where it was. A lock keeps it.
for (const k of ['signOut', 'forgetDevice'] as const) {
  const out = livePass[k].bind(livePass)
  livePass[k] = async () => { try { await out() } finally { await clearView() } }
}
// Session resume (44): a restarted worker (or browser) unlocks silently for the time the user chose. The records live in
// chrome.storage.session (memory, trusted contexts) and, sealed with a server share, chrome.storage.local; see resume.ts.
const resume = createResume({
  pass: livePass,
  mem: chrome.storage.session as unknown as Parameters<typeof createResume>[0]['mem'],
  disk: browserCloseGuard(chrome.storage.local as unknown as Parameters<typeof createResume>[0]['disk']),
  rearm: (m) => env.scheduleLock(m),
})
// Every request waits (at most 10 s) for the resume at worker start, so a popup opened right after a restart sees the unlocked vault.
let resumed: Promise<unknown> = Promise.resolve()
// A lock or sign-out wipes the records and, best effort, asks the server to drop the share. A lock does not wait for either; a sign-out
// waits 2 s at most, its session is still there to ask with.
const pass = gate(livePass, () => resumed, (call) => {
  if (call === 'signOut') return leaveShare()
  void resume.wipe()
  if (liveCore().session?.isUnlocked()) dropShare()
})
async function leaveShare(): Promise<void> {
  await resume.wipe()
  await Promise.race([livePass.resumeRemove().catch(() => undefined), new Promise((ok) => setTimeout(ok, 2000))])
}
livePass.onLock(() => { forgetToken(); void resume.wipe(); void clearSiteIcons(); void chrome.storage.session?.remove?.('popup:list')?.catch?.(() => undefined) }) // the popup's cached list names every item: gone with every lock and sign-out
livePass.onTouch(() => void resume.touch())
// A new stay-unlocked time (settings, or the wizard's step 4 through setSetting) reaches the on-disk record and the server share at once (81).
{
  const setMin = livePass.setAutoLockMinutes.bind(livePass)
  livePass.setAutoLockMinutes = async (m: number) => { const r = await setMin(m); await resume.settingChanged().catch(() => undefined); return r }
  const setSetting = livePass.setSetting.bind(livePass) as (k: string, v: unknown) => Promise<unknown>
  ;(livePass as unknown as { setSetting: typeof setSetting }).setSetting = async (k, v) => { const r = await setSetting(k, v); if (k === 'autoLockMin') await resume.settingChanged().catch(() => undefined); return r }
}
// Wraps pass.lock/pass.signOut so a user lock, the auto-lock alarm and a sign-out tell the paired desktop app.
const desktop = createDesktopPair(pass, env, () => {
  const p = chrome.runtime.connectNative('io.beebeeb.pass')
  return {
    postMessage: (m) => p.postMessage(m),
    disconnect: () => p.disconnect(),
    onMessage: p.onMessage,
    // lastError must be read inside the listener
    onDisconnect: { addListener: (cb) => p.onDisconnect.addListener(() => cb(chrome.runtime.lastError?.message)) },
  } satisfies Port
})
// Another account took this browser over: the pairing belongs to the one that left.
env.accountLeft = () => { void clearView(); void desktop.desktopUnpair().catch(() => undefined) }

chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === LOCK_ALARM) void pass.lock()
  else if (a.name === CLIP_ALARM) void clipClear.run()
  else if (a.name === KEEPALIVE_ALARM) void keepAlive()
  else desktop.onAlarm(a.name)
})
const liveCore = () => (livePass as unknown as { core: PassCore }).core
/** A sign-up, or a sign-in that waits for the 12 words: both live only in this worker's memory. */
const signingIn = () => signUpOpen() || awaitsKey(liveCore())
// The wake-up itself keeps the worker alive, but only while unlocked or during a sign-up or sign-in: a fresh worker has no session, so a stale
// keep-alive (left from before a reload) is cleared instead of pinning an empty worker.
async function keepAlive() {
  if (!signingIn() && (await pass.state()) !== 'unlocked') void chrome.alarms.clear(KEEPALIVE_ALARM)
}
// Chrome stops an idle worker after 30 s, which would drop the session (and the held lists) and lock the vault: while unlocked (or during a sign-up or sign-in), a
// cheap extension API call every 20 s keeps it. A worker that has stopped anyway comes back locked, below.
createHeartbeat({ state: () => pass.state(), signingUp: signingIn, ping: () => chrome.runtime.getPlatformInfo() }).start()
// A password change on another device ends this session on the server: a read every 30 s while unlocked notices the 401 and shows
// the right state within a minute (see session-check.ts).
createSessionCheck({ core: liveCore }).start()
// A service-worker (re)start has dropped the in-memory session: locked, never signed out. The sealed key, PIN and
// passkey records and the snapshot stay in chrome.storage.local.
void chrome.alarms.clear(KEEPALIVE_ALARM)
void chrome.alarms.clear(LOCK_ALARM)
resumed = Promise.race([resume.start().catch(() => undefined), new Promise((ok) => setTimeout(ok, 10_000))])
// Old plaintext `recent:<vault>` id lists are never written now: remove any left from an older version, once per worker start.
void (async () => { const kv = chromeKV(chrome.storage.local); await kv.remove((await kv.keys!()).filter(legacy)) })().catch(() => undefined)
// First install: open the vault tab (welcome / sign-in). Every install, update and reload still locks.
chrome.runtime.onInstalled.addListener((d) => {
  void resume.wipe()
  void desktop.quietLock()
  if (d.reason === 'install') void chrome.tabs.create({ url: chrome.runtime.getURL('vault.html#welcome') })
})
listenExternal()
// The computer's screen lock or sleep locks the vault (Settings.lockOnSleep, on by default).
createIdleLock({ idle: chrome.idle, settings: chromeKV(chrome.storage.local), pass })
void desktop.start()

// Chrome: the worker has no clipboard, so copy/read/clear go through an offscreen document.
const offscreenOp = createOffscreenOps({
  has: async () => (await chrome.runtime.getContexts({ contextTypes: [chrome.runtime.ContextType.OFFSCREEN_DOCUMENT] })).length > 0,
  create: () => chrome.offscreen.createDocument({ url: 'offscreen.html', reasons: [chrome.offscreen.Reason.CLIPBOARD], justification: 'Copy a one-time code and clear it after 30 seconds' }),
  close: () => chrome.offscreen.closeDocument(),
  send: (op, text) => chrome.runtime.sendMessage({ t: 'offscreen-clip', op, text }),
})
const offscreenClip = {
  readText: () => offscreenOp('read'),
  writeText: async (t: string) => void (await offscreenOp('write', t)),
}
const pageClip = () => (globalThis as { navigator?: Navigator }).navigator?.clipboard
const clipboard = () => (pageClip()?.writeText ? pageClip()! : typeof chrome.offscreen?.createDocument === 'function' ? offscreenClip : undefined)

const clipClear = createClipClear({
  store: chrome.storage.session as unknown as Parameters<typeof createClipClear>[0]['store'],
  alarms: { create: (n, o) => void chrome.alarms.create(n, o), clear: (n) => void chrome.alarms.clear(n) },
  get clip() { return clipboard()! },
})
void clipClear.run() // a wake past the deadline (the page was suspended): clear now

const host: Host = {
  extId: chrome.runtime.id,
  pageUrl: (p) => chrome.runtime.getURL(p),
  store: chrome.storage.session as unknown as Host['store'],
  settings: chromeKV(chrome.storage.local),
  async activeWebTab() {
    const [t] = await chrome.tabs.query({ active: true, currentWindow: true })
    return t?.id !== undefined && t.url ? { tab: t.id, url: t.url } : undefined
  },
  // Firefox runs this as a page with a DOM: clipboardWrite lets it write, but readText needs a permission we do not ask for,
  // so the 30 s clear is a stored deadline plus an alarm (a suspended page loses timers), cleared only when the text is unreadable or still ours. Chrome's worker has no clipboard:
  // Chrome copies through the offscreen document; either way the clear is the stored deadline plus an alarm.
  async copyText(text, keep) {
    const cb = clipboard()
    if (!cb) return false
    try { await cb.writeText(text) } catch { return false }
    await clipClear.schedule(text, !keep)
    return true
  },
  openPlans() { void chrome.tabs.create({ url: PLANS_URL }) },
  async sendToTab(tab, msg) {
    try { return await chrome.tabs.sendMessage(tab, msg, { frameId: 0 }) } catch { return undefined }
  },
}
const broker = createBroker(pass, host, desktop)
// Repeat popup / vault-tab list reads are answered from the last reply (worker-cache.ts), so they never wait behind the previous popup's calls.
const reads = createReadCache((m, s, send) => broker.onMessage(m, s, send), (s) => isPopup(host, s))
pass.onLock?.(() => reads.clear())
chrome.runtime.onMessage.addListener((m, sender, send) => reads.onMessage(m, sender, send))
chrome.tabs.onActivated.addListener((i) => void broker.activated(i.tabId))
chrome.tabs.onRemoved.addListener((id) => void broker.tabClosed(id))
listenPasskeys(pass)
listenLive((m) => { reads.clear(); return chrome.runtime.sendMessage(m) })
// A page reported a user copy/cut: if it came after our write, the clipboard is theirs, so skip the clear.
chrome.runtime.onMessage.addListener((m, sender) => {
  if (sender.id !== chrome.runtime.id || !sender.tab || !m || m.t !== 'userCopy') return false
  void clipClear.userCopied(typeof m.at === 'number' ? m.at : Date.now())
  return false
})
// The popup copied a code itself (it has a clipboard): arm the same 30 s clear.
chrome.runtime.onMessage.addListener((m, sender) => {
  if (sender.id !== chrome.runtime.id || sender.tab || !m || m.t !== 'armClear' || typeof m.text !== 'string') return false
  // Only a secret arms (or restarts) the clear; a non-secret copy replaces the clipboard, so it drops a pending one.
  void clipClear.schedule(m.text, m.secret !== false)
  return false
})
// The inline menu's Unlock button: open the popup (falls back to the vault tab where openPopup is not allowed).
chrome.runtime.onMessage.addListener((m, sender) => {
  if (sender.id !== chrome.runtime.id || !sender.tab || !m || m.t !== 'openPopup') return false
  const vault = () => chrome.tabs.create({ url: chrome.runtime.getURL('vault.html') })
  // Guarded: openPopup is missing or throws synchronously in some browsers (Firefox needs a user gesture).
  try { chrome.action?.openPopup?.()?.catch(vault) ?? vault() } catch { void vault() }
  return false
})
