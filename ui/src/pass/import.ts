// Import through core (wasm): format registry, dry-run and commit. Bytes are never kept here.
import type { PassCore } from './core.ts'
import { serialise, wrote, wroteAll } from './items.ts'
import { noteLost } from './lock.ts'
import { Locked, bytesOf } from './types.ts'
import type { ImportFormat, ImportFormatInfo, ImportPreview, ImportResult, ImportSource, SessionLike } from './types.ts'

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
  return writing(core, s, () => commit(vaultId, format, bytesOf(data), password), () => wrote(core, vaultId))
}
/** The rest of an import after the server's wait. It goes on by itself, so not core.s(): it never pushes the auto-lock out. */
export async function importContinue(core: PassCore, job: string): Promise<ImportResult> {
  const s = core.session
  if (!s?.isUnlocked()) throw new Locked()
  if (!s.importContinue) throw new Error('import unavailable')
  return writing(core, s, () => s.importContinue!(job), () => wroteAll(core))
}
/** Ends a waiting import. Nothing more is sent. */
export async function importCancel(core: PassCore, job: string): Promise<ImportResult> {
  const s = core.session
  if (!s?.isUnlocked()) throw new Locked()
  if (!s.importCancel) throw new Error('import unavailable')
  const r = (await serialise(core, () => s.importCancel!(job))) as ImportResult
  core.importWaiting = false
  return r
}
/** A call of an import that writes. `importWaiting` is on from the first item to the last, so a lock says on its screen that the import stopped. */
async function writing(core: PassCore, s: SessionLike, call: () => Promise<unknown>, behind: () => void): Promise<ImportResult> {
  let r: ImportResult
  core.importWaiting = true
  try { r = (await serialise(core, call, true)) as ImportResult } catch (e) {
    if (core.session !== s) throw new Locked() // a lock, or the session ended: the lock screen says it
    core.importWaiting = false // this import is over
    throw e
  } finally { behind() }
  if (core.session !== s) { // a lock cut it off: the items after it are only counted as failed
    if (!core.session) await noteLost(core)
    throw new Locked()
  }
  core.importWaiting = !!r.wait
  return r
}
export async function importFormats(core: PassCore): Promise<ImportFormatInfo[]> {
  if (!core.env.tools) throw new Error('import unavailable')
  return core.env.tools.importFormats()
}
export async function importSources(core: PassCore): Promise<ImportSource[]> {
  if (!core.env.tools) throw new Error('import unavailable')
  return core.env.tools.importSources()
}
export async function guessImportFormat(core: PassCore, fileName: string, firstBytes: Uint8Array | string): Promise<ImportFormat | null> {
  if (!core.env.tools) throw new Error('import unavailable')
  return core.env.tools.guessImportFormat(fileName, bytesOf(firstBytes))
}
