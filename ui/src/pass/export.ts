// Encrypted and CSV export through core (wasm). The bytes go back to the caller, who drops them after the download.
import type { PassCore } from './core.ts'

export async function exportEncrypted(core: PassCore, vaultIds: string[], filePassword: string): Promise<Uint8Array> {
  const s = core.s()
  if (!s.exportEncrypted) throw new Error('export unavailable')
  if (!vaultIds.length) throw new Error('no vault chosen')
  if (!filePassword) throw new Error('file password needed')
  return s.exportEncrypted(vaultIds, filePassword)
}
export async function exportCsv(core: PassCore, vaultIds: string[], confirmToken: string): Promise<Uint8Array> {
  const s = core.s()
  if (!s.exportCsv) throw new Error('export unavailable')
  if (!vaultIds.length) throw new Error('no vault chosen')
  if (!confirmToken) throw new Error('step-up needed')
  return s.exportCsv(vaultIds, confirmToken)
}
