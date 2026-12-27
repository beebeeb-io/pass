// Encrypted and CSV export through core (wasm). The bytes go back to the caller, who drops them after the download.
import type { PassCore } from './core.ts'
import { Locked } from './types.ts'
import type { MissingFile, SessionLike, Vault } from './types.ts'
import { serialise } from './items.ts'
import { withReads } from './plan.ts'
import { vaults } from './vaults.ts'

/** Files the last encrypted export could not fetch, per core: read once, then empty. */
const missingBy = new WeakMap<PassCore, MissingFile[]>()

/** A lock or a sign-out while the export was made: no file leaves a locked app. */
function stillOpen(core: PassCore, s: SessionLike, file: Uint8Array): Uint8Array {
  if (core.session === s) return file
  file.fill(0)
  missingBy.delete(core)
  throw new Locked()
}

/** Counts the export while it is made, so a lock that stops it can say so. */
async function making<T>(core: PassCore, fn: () => Promise<T>): Promise<T> {
  core.exporting++
  try { return await withReads(core, fn) } finally { core.exporting-- }
}

export async function exportEncrypted(core: PassCore, vaultIds: string[], filePassword: string, accountPassword?: string): Promise<Uint8Array> {
  const s = core.s()
  if (!vaultIds.length) throw new Error('no vault chosen')
  if (!filePassword) throw new Error('file password needed')
  const sealed = accountPassword ? await core.sealedBytes() : undefined
  return making(core, async () => {
    if (s.exportEncryptedReport) {
      const r = await s.exportEncryptedReport(vaultIds, filePassword, accountPassword, sealed)
      missingBy.set(core, r.missing ?? [])
      return stillOpen(core, s, r.file)
    }
    if (!s.exportEncrypted) throw new Error('export unavailable')
    missingBy.set(core, [])
    return stillOpen(core, s, await s.exportEncrypted(vaultIds, filePassword, accountPassword, sealed))
  })
}
export async function exportCsv(core: PassCore, vaultIds: string[], confirmToken: string): Promise<Uint8Array> {
  const s = core.s()
  if (!s.exportCsv) throw new Error('export unavailable')
  if (!vaultIds.length) throw new Error('no vault chosen')
  if (!confirmToken) throw new Error('step-up needed')
  return making(core, async () => stillOpen(core, s, await s.exportCsv!(vaultIds, confirmToken)))
}

/** The files the last encrypted export could not fetch; read once, then empty. */
export async function exportMissing(core: PassCore): Promise<MissingFile[]> {
  const out = missingBy.get(core) ?? []
  missingBy.delete(core)
  return out
}

/** Before an export in offline: the confirm token opens reads for an hour, then every vault of the account. */
export async function openExport(core: PassCore, confirmToken: string): Promise<Vault[]> {
  if (core.plan?.state === 'offline') {
    const s = core.session
    if (!s?.openExport) throw new Error('export unavailable')
    await serialise(core, () => s.openExport!(confirmToken))
  }
  return withReads(core, () => vaults(core))
}
