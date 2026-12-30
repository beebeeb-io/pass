// Attachments. Every key and crypto step is in wasm (4 MiB chunks, random key per file); this file adapts the calls.
import type { PassCore } from './core.ts'
import { Locked } from './types.ts'
import type { AttachJob, PassApi } from './types.ts'
import { inSlot, serialise } from './items.ts'
import { onQueue } from './snapshot.ts'

/** The wasm methods the adapter calls (the SessionLike type does not list them). */
type AttachWasm = {
  attachDelete(vaultId: string, itemId: string, attachmentId: string): Promise<void>
  usage(): Promise<{ used: number; quota: number }>
}
const w = (core: PassCore) => core.s() as unknown as AttachWasm

/** Over the message bridge bytes arrive as base64. */
const bytesOf = (d: Uint8Array | string): Uint8Array => (typeof d === 'string' ? Uint8Array.from(atob(d), (c) => c.charCodeAt(0)) : d)

/** Only making the job takes a turn in the queues; the file itself goes beside them, on the job's own connection. */
async function withJob<T>(core: PassCore, vaultId: string, itemId: string, run: (j: AttachJob) => Promise<T>): Promise<T> {
  const s = core.s()
  if (!s.attachJob) throw new Error('attachments unavailable')
  const job = await inSlot(() => onQueue(s, () => s.attachJob!(vaultId, itemId)))
  try { return await run(job) } finally { try { job.free?.() } catch { /* already gone */ } }
}

export async function attachUpload(core: PassCore, vaultId: string, itemId: string, name: string, mime: string, data: Uint8Array | string): ReturnType<PassApi['attachUpload']> {
  try {
    return await serialise(core, () => withJob(core, vaultId, itemId, (j) => j.upload(name, mime, bytesOf(data), () => { if (core.session) core.touch() })), true)
  } catch (e) {
    if (e instanceof Locked) core.cutWrite = true // the lock came between the save of the item and its file: the lock screen says that something is missing
    throw e
  }
}
export async function attachDownload(core: PassCore, vaultId: string, itemId: string, attachmentId: string): ReturnType<PassApi['attachDownload']> {
  return serialise(core, () => withJob(core, vaultId, itemId, (j) => j.download(attachmentId)))
}
export async function attachDelete(core: PassCore, vaultId: string, itemId: string, attachmentId: string): ReturnType<PassApi['attachDelete']> {
  return serialise(core, () => w(core).attachDelete(vaultId, itemId, attachmentId), true)
}
export async function usage(core: PassCore): ReturnType<PassApi['usage']> {
  const u = await w(core).usage()
  return { used: u.used, limit: u.quota }
}
