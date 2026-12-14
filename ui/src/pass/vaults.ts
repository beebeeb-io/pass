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

export async function createVault(core: PassCore, name: string): Promise<Vault> {
  const clean = name.trim()
  if (!clean) throw new Error('A vault needs a name.')
  const r = await (core.s() as unknown as WithColor).createVault(clean, 'vault')
  forgetVaults(core)
  return { id: r.id, role: 'owner', revision: r.revision, name: clean, icon: 'vault', color: '' }
}

export async function updateVault(core: PassCore, vaultId: string, meta: { name: string; icon: string; color?: string }, baseRevision: number): Promise<number> {
  const name = meta.name.trim()
  if (!name) throw new Error('A vault needs a name.')
  try { return await (core.s() as unknown as WithColor).updateVaultMeta(vaultId, name, meta.icon, baseRevision, meta.color) } catch (e) { throw mapConflict(e) } finally { forgetVaults(core) }
}

export async function renameVault(core: PassCore, vaultId: string, name: string, baseRevision: number): Promise<number> {
  const v = (await vaults(core)).find((x) => x.id === vaultId)
  return updateVault(core, vaultId, { name, icon: v?.icon || 'vault', color: v?.color }, baseRevision)
}

export async function deleteVault(core: PassCore, vaultId: string, baseRevision: number): Promise<void> {
  const s = core.s()
  if (!s.deleteVault) throw new Error('Deleting a vault is not available.')
  try { await s.deleteVault(vaultId, baseRevision) } catch (e) { throw mapConflict(e) } finally { forgetVaults(core) }
}

export async function moveItem(core: PassCore, from: string, to: string, itemId: string): Promise<void> {
  if (from === to) throw new Error('The item is already in that vault.')
  const s = core.s()
  if (!s.moveItem) throw new Error('Moving items is not available.')
  try { await s.moveItem(from, to, itemId) } catch (e) { throw mapConflict(e) } finally { wrote(core, from, to) }
}
