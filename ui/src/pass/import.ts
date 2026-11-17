// Import through core (wasm): dry-run and commit. Format registry calls (importFormats, guessImportFormat) are stubs.
import type { PassCore } from './core.ts'
import { bytesOf } from './types.ts'
import type { ImportFormat, ImportFormatInfo, ImportPreview, ImportResult } from './types.ts'

export async function importPreview(core: PassCore, format: ImportFormat, data: Uint8Array | string): Promise<ImportPreview> {
  if (!core.env.importPreview) throw new Error('import unavailable')
  core.s() // must be unlocked
  return core.env.importPreview(format, bytesOf(data))
}
export async function importCommit(core: PassCore, vaultId: string, format: ImportFormat, data: Uint8Array | string): Promise<ImportResult> {
  const s = core.s()
  if (!s.importCommit) throw new Error('import unavailable')
  return (await s.importCommit(vaultId, format, bytesOf(data))) as ImportResult
}
export async function importFormats(_core: PassCore): Promise<ImportFormatInfo[]> { throw new Error('not implemented') }
export async function guessImportFormat(_core: PassCore, _fileName: string, _firstBytes: Uint8Array | string): Promise<ImportFormat | null> { throw new Error('not implemented') }
