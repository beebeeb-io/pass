// Import through core (wasm): format registry, dry-run and commit. Bytes are never kept here.
import type { PassCore } from './core.ts'
import { serialise, wrote } from './items.ts'
import { noteLost } from './lock.ts'
import { Locked, bytesOf } from './types.ts'
import type { ImportFormat, ImportFormatInfo, ImportPreview, ImportResult } from './types.ts'

// `password` is for formats whose registry entry says needsPassword (kdbx, beebeeb); the host passes it on to wasm.
type WithPw<F> = F extends (...a: infer A) => infer R ? (...a: [...A, string?]) => R : never

export async function importPreview(core: PassCore, format: ImportFormat, data: Uint8Array | string, password?: string): Promise<ImportPreview> {
  if (!core.env.importPreview) throw new Error('import unavailable')
  core.s() // must be unlocked
  return (core.env.importPreview as WithPw<NonNullable<typeof core.env.importPreview>>)(format, bytesOf(data), password)
}
export async function importCommit(core: PassCore, vaultId: string, format: ImportFormat, data: Uint8Array | string, password?: string): Promise<ImportResult> {
  const s = core.s()
  if (!s.importCommit) throw new Error('import unavailable')
  const commit = (s.importCommit as WithPw<NonNullable<typeof s.importCommit>>).bind(s)
  let r: ImportResult
  try { r = (await serialise(core, () => commit(vaultId, format, bytesOf(data), password), true)) as ImportResult } finally { wrote(core, vaultId) }
  if (core.session !== s) { // a lock cut it off: the items after it are only counted as failed
    if (!core.session) { core.cutWrite = true; await noteLost(core) }
    throw new Locked()
  }
  return r
}
export async function importFormats(core: PassCore): Promise<ImportFormatInfo[]> {
  if (!core.env.tools) throw new Error('import unavailable')
  return core.env.tools.importFormats()
}
export async function guessImportFormat(core: PassCore, fileName: string, firstBytes: Uint8Array | string): Promise<ImportFormat | null> {
  if (!core.env.tools) throw new Error('import unavailable')
  return core.env.tools.guessImportFormat(fileName, bytesOf(firstBytes))
}
