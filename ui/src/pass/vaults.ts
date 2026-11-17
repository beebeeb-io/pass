// Vaults. createVault/renameVault/updateVault/deleteVault/moveItem are filled by later tasks.
import type { PassCore } from './core.ts'
import type { Vault } from './types.ts'

export async function vaults(core: PassCore): Promise<Vault[]> {
  return (await core.s().listVaults()) as Vault[]
}
export async function createVault(_core: PassCore, _name: string): Promise<Vault> { throw new Error('not implemented') }
export async function renameVault(_core: PassCore, _vaultId: string, _name: string, _baseRevision: number): Promise<number> { throw new Error('not implemented') }
export async function updateVault(_core: PassCore, _vaultId: string, _meta: { name: string; icon: string; color?: string }, _baseRevision: number): Promise<number> { throw new Error('not implemented') }
export async function deleteVault(_core: PassCore, _vaultId: string, _baseRevision: number): Promise<void> { throw new Error('not implemented') }
export async function moveItem(_core: PassCore, _from: string, _to: string, _itemId: string): Promise<void> { throw new Error('not implemented') }
