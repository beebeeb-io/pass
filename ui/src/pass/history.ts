// Item history: the server keeps the previous ciphertext of every save; the wasm session opens and restores them.
import type { PassCore } from './core.ts'
import type { ItemRevision, PassApi } from './types.ts'
import { mapConflict } from '../edit.ts'
import { serialise, wrote } from './items.ts'

/** Revisions of one item, newest first. */
export async function itemHistory(core: PassCore, ...[vaultId, itemId]: Parameters<PassApi['itemHistory']>): ReturnType<PassApi['itemHistory']> {
  const s = core.s()
  if (!s.itemHistory) throw new Error('Item history is not available.')
  return normaliseRevisions(await s.itemHistory(vaultId, itemId))
}

/** A revision with its display number: seq 1 = oldest, n = newest. `revision` stays the server number (restore uses it). */
export type NumberedRevision = ItemRevision & { seq: number }

/** Epoch ms from seconds, ms or an ISO string; 0 when unreadable. */
function toMs(v: unknown): number {
  if (typeof v === 'string') { const t = /^\d+(\.\d+)?$/.test(v) ? Number(v) : Date.parse(v); return Number.isFinite(t) ? toMs(t) : 0 }
  if (typeof v !== 'number' || !Number.isFinite(v) || v <= 0) return 0
  return v < 1e11 ? Math.round(v * 1000) : Math.round(v)
}

/** Accepts wasm (`created_at`) or camel (`createdAt`) revisions; returns newest first with `createdAt` in ms and a contiguous `seq`. */
export function normaliseRevisions(raw: unknown[]): NumberedRevision[] {
  const sorted = raw.map(r => r as Record<string, unknown>).sort((a, b) => Number(b.revision) - Number(a.revision))
  const n = sorted.length
  return sorted.map((r, i) => ({
    revision: Number(r.revision),
    createdAt: toMs(r.createdAt ?? r.created_at),
    seq: n - i,
    item: r.item as ItemRevision['item'],
  }))
}

/** Writes an old revision back as a new save; returns the new revision number. */
export async function restoreRevision(core: PassCore, ...[vaultId, itemId, revision]: Parameters<PassApi['restoreRevision']>): ReturnType<PassApi['restoreRevision']> {
  const s = core.s()
  if (!s.restoreRevision) throw new Error('Restoring a version is not available.')
  try { return await serialise(core, () => s.restoreRevision!(vaultId, itemId, revision), true) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
}
