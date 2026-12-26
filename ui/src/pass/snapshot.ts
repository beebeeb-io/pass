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
/** Per session: the last list the server itself gave, and the vaults the cache in wasm holds whole. */
type Copy = { ids?: string[]; pulled: Set<string> }
const copies = new WeakMap<SessionLike, Copy>()
const copyOf = (s: SessionLike): Copy => {
  let c = copies.get(s)
  if (!c) copies.set(s, (c = { pulled: new Set() }))
  return c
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
  if (!s?.isUnlocked() || !s.snapshotExport) return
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
  try { await core.env.local.set({ [KEY]: s.snapshotExport() }) } catch { /* best effort: the next sync tries again */ }
}
export const dropSnapshot = (core: PassCore): Promise<void> => core.env.local.remove([KEY])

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
export const OTHER_QUEUED = ['products', 'accountEmail', 'importCommit', 'pinSet', 'pinRemove', 'passkeyEnrollOptions', 'linkPending', 'linkApproveTyped', 'linkDeny', 'linkClaimBySession', 'linkClaimByCode', 'linkAnonReview',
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
    await writeSnapshot(core, s)
  }
  const forget = async (a: any[]) => { // the mirror must not serve the pre-save copy
    ;(s as any).forgetCached?.(a[0], a[1])
    await catchUp(a[0])
  }
  // A list or a pull: `keeps` says whether an error is worth loading the stored copy for and trying once more (it then serves
  // that copy). `live` is false when the answer was not the server's own (the copy answered), so it never counts as pulled.
  const read = (name: string, keeps: (msg: string, a: any[]) => boolean, post: (a: any[], r: any, live: boolean) => Promise<void> | void) => {
    const orig = (s as any)[name] as ((...a: any[]) => Promise<any>) | undefined
    if (typeof orig !== 'function') return
    ;(s as any)[name] = (...a: any[]) => {
      return queue(async () => {
        tellState()
        const m = core.missed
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
  read('listVaults', (msg) => transient(msg), async (_a, r, live) => {
    const c = copyOf(s)
    // Not the server's own answer, or the crate served its rows from a cache: no new list to trust.
    if (!live || s.vaultRowsLive?.() === false) return // keeps the last list the server itself gave: a vault not pulled yet still blocks the write
    const ids = (Array.isArray(r) ? r : (r?.vaults ?? [])).map((v: any) => v?.id).filter((id: unknown): id is string => typeof id === 'string')
    offlineLoaded.delete(s)
    c.ids = ids
    for (const id of [...c.pulled]) if (!ids.includes(id)) c.pulled.delete(id)
    await writeSnapshot(core, s)
  })
  read('pullItems', (msg, a) => a[1] === 0 && transient(msg) && !(/^http (403|404)\b/i.test(msg.trim()) && !planRefusalIn(msg)), async (a, r, live) => {
    if (!live || offlineLoaded.has(s)) return
    const c = copyOf(s)
    if (a[1] === 0) (s as any).cacheFetched?.(a[0], JSON.stringify(r)) // the snapshot is exported from the cache
    else await mirror(a[0]) // a delta answer is not a full list: the cached pull catches the mirror up
    c.pulled.add(a[0])
    await writeSnapshot(core, s)
  })
  wrap('syncVault')
  for (const n of ['pullChanged', 'recordUse', 'lastUsed', ...OTHER_QUEUED]) wrap(n) // the live socket's pull, the usage log, the rest
  for (const n of ['attachUpload', 'attachDownload', 'attachDelete', 'usage']) wrap(n)
  wrap('saveItem', forget, guard)
  wrap('saveItemFrom', forget, guard)
  wrap('deleteItem', forget, guard)
  wrap('restoreRevision', forget, guard)
  // This one puts what it wrote in the cache itself, so nothing is dropped from it here.
  wrap('sealKeyEntries', async (_a, r) => { for (const id of new Set<string>((r?.sealed ?? []).map((x: { vault_id: string }) => x.vault_id))) await catchUp(id) }, guard)
  // The share / key hand-over path and the other async calls below are `&self` or `&mut self` in wasm too: any two in flight at
  // once (the people list refresh, the invite poll, an approve, an item history capture) fail with "recursive use of an object".
  for (const n of ['pushItemShares', 'members', 'invite', 'invites', 'vaultInvites', 'acceptInvite', 'declineInvite', 'ownUserId', 'approveInvite',
    'finishInvite', 'fingerprint', 'safety', 'peerRepin', 'setRole', 'removeMember', 'transferOwnership', 'shareItem',
    'myItemShares', 'revokeItemShare', 'memberItemShares', 'sharedItems', 'openSharedItem', 'itemHistory', 'saveItemMerged', 'rebaseItem', 'moveItem',
    'healthReport', 'breachCheck', 'emergencyList', 'emergencyInvite', 'emergencyFingerprint', 'emergencySafety',
    'emergencyConfirm', 'emergencyCodes', 'emergencyAccept', 'emergencyRequest', 'emergencyDecide', 'emergencyRemove', 'emergencyOpen',
    'sendCreate', 'sendList', 'sendRevoke', 'exportEncrypted', 'exportCsv']) wrap(n)
  wrap('leaveVault', (a) => dropFromCopy(core, s, a[0]))
  wrap('emptyOldTrash', (_a, r) => { if (r?.erased?.length) return writeSnapshot(core, s) }, () => { if (mayWrite(core.plan)) guard() })
  wrap('createVault', undefined, guard)
  wrap('updateVaultMeta', undefined, guard)
  wrap('travelSet', (a) => { if (a[0]) return dropSnapshot(core) }) // turning it on wipes the copy; turning it off keeps it
  wrap('vaultTravelSafe', (a) => { if (a[1] === false) return dropSnapshot(core) })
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
  try { s.snapshotLoad(snap) } catch { return false }
  offlineLoaded.add(s)
  const c = copyOf(s)
  c.ids = undefined
  c.pulled = new Set()
  try {
    const u = snap instanceof Uint8Array ? snap : new Uint8Array(snap as unknown as ArrayBuffer)
    const j = JSON.parse(new TextDecoder().decode(u))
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
