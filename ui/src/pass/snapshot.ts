// Offline snapshot (web + extension). The wasm session exports ciphertext only (vault keys stay wrapped under pass_root), so
// the blob may sit in KV key `snapshot`. Written after every successful sync, loaded after a password unlock with no network
// (read-only), wiped on sign-out (auth.ts KEY_LIST) and whenever travel mode changes (hidden vaults must not survive in it).
import type { PassCore } from './core.ts'
import type { SessionLike } from './types.ts'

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

/** Hooks the session once: a successful pull/list is a sync (snapshot written after it); a travel change wipes the snapshot;
 *  writes are refused while the session came from a snapshot and the server is still unreachable. */
export function attachSnapshot(core: PassCore, s: SessionLike | undefined = core.session): void {
  if (!s || wrapped.has(s)) return
  wrapped.add(s)
  const after = (name: 'listVaults' | 'pullItems' | 'travelSet' | 'vaultTravelSafe', fn: () => Promise<void>) => {
    const orig = (s as any)[name] as ((...a: any[]) => Promise<any>) | undefined
    if (typeof orig !== 'function') return
    ;(s as any)[name] = async (...a: any[]) => { const r = await orig.apply(s, a); await fn(); return r }
  }
  after('listVaults', () => writeSnapshot(core, s))
  after('pullItems', () => writeSnapshot(core, s))
  after('travelSet', () => dropSnapshot(core))
  after('vaultTravelSafe', () => dropSnapshot(core))
  for (const name of ['saveItem', 'deleteItem', 'createVault', 'updateVaultMeta'] as const) {
    const orig = (s as any)[name] as (...a: any[]) => Promise<any>
    ;(s as any)[name] = (...a: any[]) => {
      if (offlineLoaded.has(s)) { if (!isOnline(s)) return Promise.reject(new OfflineReadOnly()); offlineLoaded.delete(s) }
      return orig.apply(s, a)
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
