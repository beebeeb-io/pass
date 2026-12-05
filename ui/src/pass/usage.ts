// Synced last use of an item (core's sealed usage blob). A failed record never blocks the fill or copy that caused it.
import type { PassCore } from './core.ts'
import type { UsedMap } from './types.ts'
import { serialise } from './items.ts'

/** Fire and forget: resolves either way. Logged without ids. */
export async function recordUse(core: PassCore, vaultId: string, itemId: string, key: string, atMs: number): Promise<void> {
  try {
    const s = core.session
    if (!s?.isUnlocked() || !s.recordUse) return
    await serialise(core, () => s.recordUse!(vaultId, itemId, key, atMs))
  } catch (e) { console.warn('record use failed', e instanceof Error ? e.message.replace(/[0-9a-f]{8}-[0-9a-f-]{27}/gi, '…') : '') }
}

/** Item id → key → last-used ms. Empty when unavailable. */
export async function lastUsed(core: PassCore, vaultId: string): Promise<UsedMap> {
  try {
    const s = core.session
    if (!s?.isUnlocked() || !s.lastUsed) return {}
    return (await serialise(core, () => s.lastUsed!(vaultId))) ?? {}
  } catch { return {} }
}
