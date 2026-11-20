// Item history: the server keeps the previous ciphertext of every save; the wasm session opens and restores them.
import type { PassCore } from './core.ts'
import type { ItemRevision, PassApi } from './types.ts'
import { mapConflict } from '../edit.ts'

/** Revisions of one item, newest first. */
export async function itemHistory(core: PassCore, ...[vaultId, itemId]: Parameters<PassApi['itemHistory']>): ReturnType<PassApi['itemHistory']> {
  const s = core.s()
  if (!s.itemHistory) throw new Error('Item history is not available.')
  const revs: ItemRevision[] = await s.itemHistory(vaultId, itemId)
  return [...revs].sort((a, b) => b.revision - a.revision)
}

/** Writes an old revision back as a new save; returns the new revision number. */
export async function restoreRevision(core: PassCore, ...[vaultId, itemId, revision]: Parameters<PassApi['restoreRevision']>): ReturnType<PassApi['restoreRevision']> {
  const s = core.s()
  if (!s.restoreRevision) throw new Error('Restoring a version is not available.')
  try { return await s.restoreRevision(vaultId, itemId, revision) } catch (e) { throw mapConflict(e) }
}
