// Offline snapshot (web + extension). The wasm session exports ciphertext only (vault keys stay wrapped under pass_root), so
// the blob may sit in KV key `snapshot`. Written after a full sync when every vault of the last real list was pulled whole,
// loaded after a password unlock with no network or in `offline` (read-only), wiped on sign-out (auth.ts KEY_LIST) and
// whenever travel mode changes (hidden vaults must not survive in it).
import type { PassCore } from './core.ts'
import type { SessionLike } from './types.ts'
import { createQueue } from './queue.ts'
import { mayWrite, planRefusalIn } from './plan-state.ts'

const KEY = 'snapshot'
const wrapped = new WeakSet<SessionLike>()
const offlineLoaded = new WeakSet<SessionLike>()
/** Sessions the stored copy was already handed to (at unlock, or by `loadCopy`), so the bytes never load twice. */
const loadedOnce = new WeakSet<SessionLike>()
/** Per session: the last list the server itself gave, and the vaults the cache in wasm holds whole.
 *  `list`: the list JSON last seen, so the copy is written only after a change. `at`: when a copy was last stored.
 *  `held`: vaults the stored copy held whole, loaded at the first list of the session before the server answered. */
type Copy = { ids?: string[]; pulled: Set<string>; list?: string; at?: number; held?: string[] }
const copies = new WeakMap<SessionLike, Copy>()
const copyOf = (s: SessionLike): Copy => {
  let c = copies.get(s)
  if (!c) copies.set(s, (c = { pulled: new Set() }))
  return c
}
/** How long the copy waits for the session to be quiet before it is sealed again and stored. */
export const COPY_QUIET_MS = 2000
/** One timer per session: a change while it stands does nothing more. */
const timers = new WeakMap<SessionLike, ReturnType<typeof setTimeout>>()
function stopTimer(s: SessionLike): void {
  const t = timers.get(s)
  if (t !== undefined) { clearTimeout(t); timers.delete(s) }
}
/** The one queue of each wrapped session, so `openCopy` runs on it too. */
const queues = new WeakMap<SessionLike, <T>(fn: () => Promise<T>) => Promise<T>>()
/** Runs `fn` on the queue of this session, for the calls that are not async themselves (the pin store): they throw while an async
 *  call holds the wasm object. Never from inside a call that is itself in the queue: that one would wait for itself. */
export function onQueue<T>(s: object, fn: () => T | Promise<T>): Promise<T> {
  const run = async () => fn()
  const q = queues.get(s as SessionLike)
  return q ? q(run) : run()
}
export class OfflineReadOnly extends Error { constructor() { super('offline_read_only') } }

const isOnline = (s: SessionLike): boolean => s.isOnline ? s.isOnline() : (typeof navigator === 'undefined' ? true : navigator.onLine !== false)

export async function writeSnapshot(core: PassCore, s: SessionLike | undefined = core.session): Promise<void> {
  if (core.leaving || !s?.isUnlocked() || !s.snapshotExport) return
  const c = copyOf(s)
  // The copy must hold every vault of the last real list, and a list without its items is no reason to write it.
  if (c.ids !== undefined) {
    if (!c.ids.every((id) => c.pulled.has(id))) return
    if (c.ids.length === 0 && !mayWrite(core.plan)) return
  } else if (c.pulled.size === 0) return
  if (core.plan?.state === 'offline') {
    const have = await core.env.local.get([KEY]).catch((): Record<string, unknown> => ({}))
    if (!have[KEY]) return
  }
  try { await core.env.local.set({ [KEY]: s.snapshotExport() }); c.at = Date.now() } catch { /* best effort: the next sync tries again */ }
}
export const dropSnapshot = (core: PassCore): Promise<void> => core.env.local.remove([KEY])

/** Writes the copy once the session has been quiet for COPY_QUIET_MS: one timer per session, a second call while it stands does nothing. */
export function copySoon(core: PassCore, s: SessionLike | undefined = core.session): void {
  if (!s || timers.has(s)) return
  const t = setTimeout(() => { void flushCopy(core, s) }, COPY_QUIET_MS)
  ;(t as unknown as { unref?: () => void }).unref?.()
  timers.set(s, t)
}

/** Stops the timer and writes the copy now, on the queue of this session: only while that session is still open and no sign-out began. */
export function flushCopy(core: PassCore, s: SessionLike | undefined = core.session): Promise<void> {
  if (!s) return Promise.resolve()
  stopTimer(s)
  if (core.session !== s || core.leaving) return Promise.resolve()
  const run = () => writeSnapshot(core, s)
  const q = queues.get(s)
  return q ? q(run) : run()
}

/** The stored bytes as text (a Uint8Array, an ArrayBuffer, a number array or a string). */
function snapText(raw: unknown): string {
  if (typeof raw === 'string') return raw
  return new TextDecoder().decode(toBytes(raw))
}
function toBytes(raw: unknown): Uint8Array {
  if (raw instanceof Uint8Array) return raw
  if (raw instanceof ArrayBuffer) return new Uint8Array(raw)
  if (typeof raw === 'string') return new TextEncoder().encode(raw)
  return new Uint8Array(raw as ArrayLike<number>)
}

/** A vault this person left goes out of the stored copy, whatever the plan is; the rest of the copy stays as it was. */
async function dropFromCopy(core: PassCore, s: SessionLike, vaultId: string): Promise<void> {
  const c = copyOf(s)
  c.pulled.delete(vaultId)
  c.ids = c.ids?.filter((id) => id !== vaultId)
  const snap = (await core.env.local.get([KEY]))[KEY] as Uint8Array | undefined
  if (!snap) return
  const j = JSON.parse(new TextDecoder().decode(snap instanceof Uint8Array ? snap : new Uint8Array(snap as unknown as ArrayBuffer)))
  const rest = (j.vaults ?? []).filter((v: any) => v?.row?.id !== vaultId)
  if (!rest.length) return dropSnapshot(core)
  await core.env.local.set({ [KEY]: new TextEncoder().encode(JSON.stringify({ ...j, vaults: rest })) })
}

/** Async session methods (the wasm borrow is held until they settle) that the wrapper below queues without a snapshot hook.
 *  test/wasm-queue.test.ts fails when an async method of SessionLike is in neither this list, the wrap() calls below, nor
 *  UNQUEUED_ASYNC, so a new wasm call cannot bypass the one queue. */
export const OTHER_QUEUED = ['products', 'accountEmail', 'importCommit', 'importContinue', 'importCancel', 'pinSet', 'pinRemove', 'passkeyEnrollOptions', 'linkPending', 'linkApproveTyped', 'linkDeny', 'linkClaimBySession', 'linkClaimByCode', 'linkAnonReview',
  'stepUp', 'deleteAccount', 'sessions', 'revokeSession', 'revokeOthers', 'devices', 'activity', 'registerDevice', 'deleteVault', 'travelState', 'exportResume', 'resumeRemove', 'openPasswordCopy', 'ensurePasswordCopy', 'changePassword', 'revealKeyEntry',
  'passAccess', 'openExport', 'exportEncryptedReport', 'unlockWithRecoveryPhrase']
/** Run before the wrapper exists (sign-in and unlock paths) or end the session (sign-out), so they cannot be queued. */
export const UNQUEUED_ASYNC = ['signIn', 'verifySecondFactor', 'signOutRemote', 'resumeSealed', 'unlockPassword',
  'pinUnlock', 'passkeySignIn', 'passkeyUnlock', 'resumeFromDesktop', 'resume', 'linkStart', 'linkPoll', 'linkFinish', 'linkStartAnon', 'linkFinishDevice']

/** Hooks the session once. wasm-bindgen async methods hold a borrow on the session until they finish, and a second call made
 *  meanwhile throws "recursive use of an object" (an upload racing the list refresh). So every async session call goes through
 *  one queue, and the snapshot work (cache mirror, export: sync `&mut` calls) runs inside its call, when nothing else is active.
 *  A successful pull/list is a sync (snapshot written after it); a travel change wipes the snapshot; writes are refused while
 *  the session came from a snapshot and the server is still unreachable. */
export function attachSnapshot(core: PassCore, s: SessionLike | undefined = core.session): void {
  if (!s || wrapped.has(s)) return
  wrapped.add(s)
  const queue = createQueue() // the one queue of this wasm object: every async method below runs through it
  queues.set(s, queue)
  let preloaded = false // the marked copy was offered to the crate before the first list of this session
  // The crate must know the plan state the core holds, e.g. to serve the rows it has instead of syncing.
  const tellState = () => { try { if (s.passState?.() !== core.plan?.state) s.setPassState?.(core.plan?.state) } catch { /* older crate: no state */ } }
  const wrap = (name: string, post?: (args: any[], result: any) => Promise<void> | void, pre?: () => void) => {
    const orig = (s as any)[name] as ((...a: any[]) => Promise<any>) | undefined
    if (typeof orig !== 'function') return
    ;(s as any)[name] = (...a: any[]) => {
      return queue(async () => {
        tellState()
        pre?.()
        const r = await orig.apply(s, a)
        try { await post?.(a, r) } catch { /* snapshot only */ }
        return r
      })
    }
  }
  guardUnlocked(s)
  const guard = () => { if (offlineLoaded.has(s)) { if (!isOnline(s)) throw new OfflineReadOnly(); offlineLoaded.delete(s) } }
  // The mirror (the cache the snapshot is exported from) must equal the current list: after a delta pull or a local write the
  // cached incremental pull (the unwrapped syncVault: we are already inside the queue) brings the changes in, then the snapshot is written.
  const origSync = (s as any).syncVault as ((v: string) => Promise<unknown>) | undefined
  const mirror = async (vaultId: string) => { if (!offlineLoaded.has(s) && origSync) await origSync.call(s, vaultId) }
  const catchUp = async (vaultId: string) => { // pick the change up and snapshot it
    const m = core.missed
    try { await mirror(vaultId) } catch { copyOf(s).pulled.delete(vaultId); return } // the mirror missed the save: no copy write
    if (core.missed !== m) { copyOf(s).pulled.delete(vaultId); return } // the answer was offline: this vault is not whole
    copySoon(core, s)
  }
  const forget = async (a: any[]) => { // the mirror must not serve the pre-save copy
    ;(s as any).forgetCached?.(a[0], a[1])
    await catchUp(a[0])
  }
  // A list or a pull: `keeps` says whether an error is worth loading the stored copy for and trying once more (it then serves
  // that copy). `live` is false when the answer was not the server's own (the copy answered), so it never counts as pulled.
  // `pre` runs inside the turn, before the call itself.
  const read = (name: string, keeps: (msg: string, a: any[]) => boolean, post: (a: any[], r: any, live: boolean) => Promise<void> | void, pre?: () => Promise<void> | void) => {
    const orig = (s as any)[name] as ((...a: any[]) => Promise<any>) | undefined
    if (typeof orig !== 'function') return
    ;(s as any)[name] = (...a: any[]) => {
      return queue(async () => {
        tellState()
        const m = core.missed
        if (pre) { try { await pre() } catch { /* snapshot only */ } }
        let r: any
        try { r = await orig.apply(s, a) } catch (e) {
          const msg = e instanceof Error ? e.message : String(e)
          if (!keeps(msg, a) || offlineLoaded.has(s) || !(await loadCopy(core, s))) throw e
          r = await orig.apply(s, a) // served from the copy now
        }
        try { await post(a, r, core.missed === m) } catch { /* snapshot only */ }
        return r
      })
    }
  }
  const transient = (msg: string): boolean => /^(network\b|http \d+)/i.test(msg.trim()) && !/^http 401\b/i.test(msg.trim())
  const keepsFull = (msg: string, a: any[]): boolean => a[1] === 0 && transient(msg) && !(/^http (403|404)\b/i.test(msg.trim()) && !planRefusalIn(msg))
  // Before the first list of this session: a marked copy is handed to the crate (only what changed is fetched then), but nothing
  // is marked read-only and nothing is drawn: rows are shown only after the server answered.
  const startWithCopy = async () => {
    if (preloaded) return
    preloaded = true
    const c = copyOf(s)
    if (!s.pullRows || !s.snapshotLoad || offlineLoaded.has(s) || core.plan?.state === 'offline') return
    try {
      const raw = (await core.env.local.get([KEY]))[KEY]
      if (!raw) return
      const j = JSON.parse(snapText(raw))
      if (j?.marked !== true) return
      s.snapshotLoad(toBytes(raw))
      loadedOnce.add(s)
      const held: string[] = []
      for (const v of j?.vaults ?? []) {
        const id = v?.row?.id
        if (typeof id === 'string' && Number(v?.revision) > 0) held.push(id)
      }
      c.held = held
    } catch { /* no copy: go on as the first list of a session */ }
  }
  read('listVaults', (msg) => transient(msg), async (_a, r, live) => {
    const c = copyOf(s)
    // Not the server's own answer, or the crate served its rows from a cache: no new list to trust.
    if (!live || s.vaultRowsLive?.() === false) {
      // A copy that was loaded before the list answers what the server would have: read-only from here on.
      if (c.held?.length && !offlineLoaded.has(s)) {
        offlineLoaded.add(s)
        c.ids = undefined
        c.pulled = new Set(c.held)
      }
      return // keeps the last list the server itself gave: a vault not pulled yet still blocks the write
    }
    c.held = undefined // the server's list names what lives: the held ids are done
    const ids = (Array.isArray(r) ? r : (r?.vaults ?? [])).map((v: any) => v?.id).filter((id: unknown): id is string => typeof id === 'string')
    offlineLoaded.delete(s)
    c.ids = ids
    for (const id of [...c.pulled]) if (!ids.includes(id)) c.pulled.delete(id)
    const now = JSON.stringify(r)
    if (now !== c.list || Date.now() - (c.at ?? 0) > 600_000) copySoon(core, s)
    c.list = now
  }, startWithCopy)
  const afterRead = (a: any[], r: any) => {
    const c = copyOf(s)
    const first = !c.pulled.has(a[0])
    c.pulled.add(a[0])
    if (first || (a[1] > 0 && r.items?.length)) copySoon(core, s)
  }
  read('pullRows', keepsFull, (a, r, live) => {
    if (!live || offlineLoaded.has(s)) return
    afterRead(a, r) // the crate's cache keeps the rows and holds the item keys: no mirror, no cacheFetched
  })
  read('pullItems', keepsFull, async (a, r, live) => {
    if (!live || offlineLoaded.has(s)) return
    const c = copyOf(s)
    if (a[1] === 0) (s as any).cacheFetched?.(a[0], JSON.stringify(r)) // the snapshot is exported from the cache
    else await mirror(a[0]) // a delta answer is not a full list: the cached pull catches the mirror up
    c.pulled.add(a[0])
    copySoon(core, s)
  })
  wrap('syncVault')
  for (const n of ['pullChanged', 'recordUse', 'lastUsed', ...OTHER_QUEUED]) wrap(n) // the live socket's pull, the usage log, the rest
  for (const n of ['attachDelete', 'usage']) wrap(n)
  // A session whose save and delete keep the cache itself (pullRows) needs no mirror after a save: only the copy is written again.
  const afterSave = s.pullRows ? () => copySoon(core, s) : forget
  wrap('saveItem', afterSave, guard)
  wrap('saveItemFrom', afterSave, guard)
  wrap('deleteItem', afterSave, guard)
  wrap('restoreRevision', forget, guard)
  // This one puts what it wrote in the cache itself, so nothing is dropped from it here.
  wrap('sealKeyEntries', async (_a, r) => { for (const id of new Set<string>((r?.sealed ?? []).map((x: { vault_id: string }) => x.vault_id))) await catchUp(id) }, guard)
  // The share / key hand-over path and the other async calls below are `&self` or `&mut self` in wasm too: any two in flight at
  // once (the people list refresh, the invite poll, an approve, an item history capture) fail with "recursive use of an object".
  for (const n of ['pushItemShares', 'members', 'invite', 'invites', 'vaultInvites', 'acceptInvite', 'declineInvite', 'ownUserId', 'approveInvite',
    'finishInvite', 'fingerprint', 'safety', 'peerRepin', 'setRole', 'removeMember', 'transferOwnership', 'shareItem',
    'myItemShares', 'revokeItemShare', 'memberItemShares', 'sharedItems', 'openSharedItem', 'itemHistory', 'saveItemMerged', 'rebaseItem', 'moveItem',
    'healthStart', 'breachCheck', 'emergencyList', 'emergencyInvite', 'emergencyFingerprint', 'emergencySafety',
    'emergencyConfirm', 'emergencyCodes', 'emergencyAccept', 'emergencyRequest', 'emergencyDecide', 'emergencyRemove', 'emergencyOpen',
    'sendCreate', 'sendList', 'sendRevoke', 'exportEncrypted', 'exportCsv']) wrap(n)
  wrap('leaveVault', (a) => dropFromCopy(core, s, a[0]))
  wrap('emptyOldTrash', (_a, r) => { if (r?.erased?.length) copySoon(core, s) }, () => { if (mayWrite(core.plan)) guard() })
  wrap('createVault', undefined, guard)
  wrap('updateVaultMeta', undefined, guard)
  // Turning travel mode on, or a vault that is not safe to travel: stop the timer, empty what the copy held, drop it at once.
  const wipeCopy = (): Promise<void> => {
    stopTimer(s)
    const c = copyOf(s)
    c.pulled = new Set()
    c.ids = undefined
    c.list = undefined
    c.held = undefined
    return dropSnapshot(core)
  }
  wrap('travelSet', (a) => { if (a[0]) return wipeCopy() }) // turning it on wipes the copy; turning it off keeps it
  wrap('vaultTravelSafe', (a) => { if (a[1] === false) return wipeCopy() })
}

/** `isUnlocked` is a sync `&self` wasm call: while an async call holds the session's borrow it throws "recursive use of an object",
 *  and core.s() runs it before every call (a sidebar count fetch racing a vault open made the open fail). A borrow clash answers with the last known
 *  state (primed at attach, locked if never answered); any other error still throws. */
export function guardUnlocked(s: SessionLike): void {
  guardBool(s, 'isUnlocked')
  guardBool(s, 'isSignedIn') // the popup's state() asks it on every open, beside the previous open's wasm calls (88: one open in ~40 failed with a borrow clash)
}
function guardBool(s: SessionLike, name: 'isUnlocked' | 'isSignedIn'): void {
  if (typeof s[name] !== 'function') return
  const orig = s[name].bind(s)
  let last = false // fail-safe: a clash before any real answer stays locked / signed out
  try { last = orig() } catch { /* busy at attach time: stays false until a call answers */ }
  s[name] = () => {
    try { return (last = orig()) } catch (e) {
      if (/recursive use of an object|unsafe aliasing/i.test(e instanceof Error ? e.message : String(e))) return last
      throw e
    }
  }
}

/** Loads the stored snapshot into the session (ciphertext only). False: no copy or it does not open. The vaults held whole
 *  are those the bytes list with a revision above 0 (0: never pulled by an older version). */
async function loadCopy(core: PassCore, s: SessionLike): Promise<boolean> {
  let snap: Uint8Array | undefined
  try { snap = (await core.env.local.get([KEY]))[KEY] as Uint8Array | undefined } catch { return false }
  if (!snap || !s.snapshotLoad) return false
  if (!loadedOnce.has(s)) {
    try { s.snapshotLoad(snap) } catch { return false }
    loadedOnce.add(s)
  }
  offlineLoaded.add(s)
  const c = copyOf(s)
  c.ids = undefined
  c.pulled = new Set()
  try {
    const j = JSON.parse(snapText(snap))
    for (const v of j?.vaults ?? []) {
      const id = v?.row?.id
      if (typeof id === 'string' && Number(v?.revision) > 0) c.pulled.add(id)
    }
  } catch { /* not JSON (older or test bytes): no vault known whole */ }
  return true
}

/** After an unlock: with no network, or in `offline`, load the stored snapshot so the list is readable. True when it was loaded. */
export async function loadOfflineSnapshot(core: PassCore): Promise<boolean> {
  const s = core.session
  if (!s?.isUnlocked() || !s.snapshotLoad) return false
  if (isOnline(s) && core.plan?.state !== 'offline') return false
  return loadCopy(core, s)
}

/** Loads the stored copy into the open session, on the session's own queue (plan `openCopy`): false when there is none or it
 *  does not open. */
export function openCopy(core: PassCore): Promise<boolean> {
  const s = core.session
  if (!s?.isUnlocked()) return Promise.resolve(false)
  attachSnapshot(core, s)
  const run = () => loadCopy(core, s)
  const q = queues.get(s)
  return q ? q(run) : run()
}

/** True when KV holds an offline copy. */
export async function hasCopy(core: PassCore): Promise<boolean> {
  try { return !!(await core.env.local.get([KEY]))[KEY] } catch { return false }
}
