// Offline snapshot (web + extension). The wasm session exports ciphertext only (vault keys stay wrapped under pass_root), so
// the blob may sit in KV key `snapshot`. Written after every successful sync, loaded after a password unlock with no network
// (read-only), wiped on sign-out (auth.ts KEY_LIST) and whenever travel mode changes (hidden vaults must not survive in it).
import type { PassCore } from './core.ts'
import type { SessionLike } from './types.ts'
import { createQueue } from './queue.ts'

const KEY = 'snapshot'
const wrapped = new WeakSet<SessionLike>()
const offlineLoaded = new WeakSet<SessionLike>()
export class OfflineReadOnly extends Error { constructor() { super('offline_read_only') } }

const isOnline = (s: SessionLike): boolean => s.isOnline ? s.isOnline() : (typeof navigator === 'undefined' ? true : navigator.onLine !== false)

export async function writeSnapshot(core: PassCore, s: SessionLike | undefined = core.session): Promise<void> {
  if (!s?.isUnlocked() || !s.snapshotExport || offlineLoaded.has(s)) return // a read-only copy never overwrites the last real sync
  try { await core.env.local.set({ [KEY]: s.snapshotExport() }) } catch { /* best effort: the next sync tries again */ }
}
export const dropSnapshot = (core: PassCore): Promise<void> => core.env.local.remove([KEY])

/** Async session methods (the wasm borrow is held until they settle) that the wrapper below queues without a snapshot hook.
 *  test/wasm-queue.test.ts fails when an async method of SessionLike is in neither this list, the wrap() calls below, nor
 *  UNQUEUED_ASYNC, so a new wasm call cannot bypass the one queue. */
export const OTHER_QUEUED = ['products', 'accountEmail', 'importCommit', 'pinSet', 'pinRemove', 'passkeyEnrollOptions', 'linkPending', 'linkApproveTyped', 'linkDeny', 'linkClaimBySession', 'linkClaimByCode', 'linkAnonReview',
  'stepUp', 'deleteAccount', 'sessions', 'revokeSession', 'revokeOthers', 'devices', 'activity', 'registerDevice', 'deleteVault', 'travelState', 'exportResume', 'resumeRemove', 'openPasswordCopy', 'ensurePasswordCopy', 'changePassword']
/** Run before the wrapper exists (sign-in and unlock paths) or end the session (sign-out), so they cannot be queued. */
export const UNQUEUED_ASYNC = ['signIn', 'verifySecondFactor', 'unlockWithRecoveryPhrase', 'signOutRemote', 'resumeSealed', 'unlockPassword',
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
  const wrap = (name: string, post?: (args: any[], result: any) => Promise<void> | void, pre?: () => void) => {
    const orig = (s as any)[name] as ((...a: any[]) => Promise<any>) | undefined
    if (typeof orig !== 'function') return
    ;(s as any)[name] = (...a: any[]) => {
      return queue(async () => {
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
  const forget = async (a: any[]) => { // the mirror must not serve the pre-save copy; then pick the change up and snapshot it
    (s as any).forgetCached?.(a[0], a[1])
    try { await mirror(a[0]) } catch { /* the next sync mirrors it */ }
    await writeSnapshot(core, s)
  }
  wrap('listVaults', () => writeSnapshot(core, s))
  wrap('pullItems', async (a, r) => {
    if (!offlineLoaded.has(s)) {
      if (a[1] === 0) (s as any).cacheFetched?.(a[0], JSON.stringify(r)) // the snapshot is exported from the cache
      else await mirror(a[0]) // a delta answer is not a full list: the cached pull catches the mirror up
    }
    await writeSnapshot(core, s)
  })
  wrap('syncVault')
  for (const n of ['pullChanged', 'recordUse', 'lastUsed', ...OTHER_QUEUED]) wrap(n) // the live socket's pull, the usage log, the rest
  for (const n of ['attachUpload', 'attachDownload', 'attachDelete', 'usage']) wrap(n)
  wrap('saveItem', forget, guard)
  wrap('deleteItem', forget, guard)
  wrap('restoreRevision', forget, guard)
  // The share / key hand-over path and the other async calls below are `&self` or `&mut self` in wasm too: any two in flight at
  // once (the people list refresh, the invite poll, an approve, an item history capture) fail with "recursive use of an object".
  for (const n of ['pushItemShares', 'members', 'invite', 'invites', 'vaultInvites', 'acceptInvite', 'declineInvite', 'ownUserId', 'approveInvite',
    'finishInvite', 'fingerprint', 'safety', 'peerRepin', 'setRole', 'removeMember', 'transferOwnership', 'leaveVault', 'shareItem',
    'myItemShares', 'revokeItemShare', 'memberItemShares', 'sharedItems', 'openSharedItem', 'itemHistory', 'saveItemMerged', 'moveItem',
    'purgeTrash', 'healthReport', 'breachCheck', 'emergencyList', 'emergencyInvite', 'emergencyFingerprint', 'emergencySafety',
    'emergencyConfirm', 'emergencyAccept', 'emergencyRequest', 'emergencyDecide', 'emergencyOpen',
    'sendCreate', 'sendList', 'sendRevoke', 'exportEncrypted', 'exportCsv']) wrap(n)
  wrap('createVault', undefined, guard)
  wrap('updateVaultMeta', undefined, guard)
  wrap('travelSet', () => dropSnapshot(core))
  wrap('vaultTravelSafe', () => dropSnapshot(core))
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

/** After an unlock: with no network, load the stored snapshot so the list is readable. True when it was loaded. */
export async function loadOfflineSnapshot(core: PassCore): Promise<boolean> {
  const s = core.session
  if (!s?.isUnlocked() || !s.snapshotLoad || isOnline(s)) return false
  const snap = (await core.env.local.get([KEY]))[KEY] as Uint8Array | undefined
  if (!snap) return false
  try { s.snapshotLoad(snap) } catch { return false }
  offlineLoaded.add(s)
  return true
}
