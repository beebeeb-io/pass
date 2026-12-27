// Vaults. Every key and crypto step is in wasm; this file maps errors and fills the optional colour.
import type { PassCore } from './core.ts'
import type { Vault } from './types.ts'
import { mapConflict } from '../edit.ts'
import { forgetVaults, noteVaults, serialise, wrote } from './items.ts'

export async function vaults(core: PassCore): Promise<Vault[]> {
  const all = (await serialise(core, () => core.s().listVaults())) as Vault[]
  noteVaults(core, all)
  return all
}

/** wasm `createVault(name, icon, color?)` and `updateVaultMeta(..., color?)` take a trailing colour the SessionLike type does not list. */
type WithColor = {
  createVault(name: string, icon: string, color?: string): Promise<{ id: string; revision: number }>
  updateVaultMeta(vaultId: string, name: string, icon: string, baseRevision: number, color?: string): Promise<number>
}

/** One write, with its icon and colour: a create followed by an update showed the list a revision that was gone a moment later,
 *  and a rename from that row was refused. */
export async function createVault(core: PassCore, name: string, look?: { icon: string; color?: string }): Promise<Vault> {
  const clean = name.trim()
  if (!clean) throw new Error('A vault needs a name.')
  const icon = look?.icon || 'vault'
  const r = await serialise(core, () => (core.s() as unknown as WithColor).createVault(clean, icon, look?.color), true)
  forgetVaults(core)
  return { id: r.id, role: 'owner', revision: r.revision, name: clean, icon, color: look?.color ?? '' }
}

export async function updateVault(core: PassCore, vaultId: string, meta: { name: string; icon: string; color?: string }, baseRevision: number): Promise<number> {
  const name = meta.name.trim()
  if (!name) throw new Error('A vault needs a name.')
  try { return await serialise(core, () => (core.s() as unknown as WithColor).updateVaultMeta(vaultId, name, meta.icon, baseRevision, meta.color), true) } catch (e) { throw mapConflict(e) } finally { forgetVaults(core) }
}

export async function renameVault(core: PassCore, vaultId: string, name: string, baseRevision: number): Promise<number> {
  const v = (await vaults(core)).find((x) => x.id === vaultId)
  return updateVault(core, vaultId, { name, icon: v?.icon || 'vault', color: v?.color }, baseRevision)
}

export async function deleteVault(core: PassCore, vaultId: string, baseRevision: number): Promise<void> {
  const s = core.s()
  if (!s.deleteVault) throw new Error('Deleting a vault is not available.')
  try { await serialise(core, () => s.deleteVault!(vaultId, baseRevision), true) } catch (e) { throw mapConflict(e) } finally { forgetVaults(core) }
}

export async function moveItem(core: PassCore, from: string, to: string, itemId: string): Promise<void> {
  if (from === to) throw new Error('The item is already in that vault.')
  const s = core.s()
  if (!s.moveItem) throw new Error('Moving items is not available.')
  try { await serialise(core, () => s.moveItem!(from, to, itemId), true) } catch (e) { throw mapConflict(e) } finally { wrote(core, from, to) }
}
