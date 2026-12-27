// Attachments. Every key and crypto step is in wasm (4 MiB chunks, random key per file); this file adapts the calls.
import type { PassCore } from './core.ts'
import type { Attachment, PassApi } from './types.ts'
import { serialise } from './items.ts'

/** The wasm methods the adapter calls (the SessionLike type does not list them). */
type AttachWasm = {
  attachUpload(vaultId: string, itemId: string, name: string, mime: string, bytes: Uint8Array, onProgress: (done: number, total: number) => void): Promise<Attachment>
  attachDownload(vaultId: string, itemId: string, attachmentId: string): Promise<Uint8Array>
  attachDelete(vaultId: string, itemId: string, attachmentId: string): Promise<void>
  usage(): Promise<{ used: number; quota: number }>
}
const w = (core: PassCore) => core.s() as unknown as AttachWasm

/** Over the message bridge bytes arrive as base64. */
const bytesOf = (d: Uint8Array | string): Uint8Array => (typeof d === 'string' ? Uint8Array.from(atob(d), (c) => c.charCodeAt(0)) : d)

export async function attachUpload(core: PassCore, vaultId: string, itemId: string, name: string, mime: string, data: Uint8Array | string): ReturnType<PassApi['attachUpload']> {
  return serialise(core, () => w(core).attachUpload(vaultId, itemId, name, mime, bytesOf(data), () => { if (core.session) core.touch() }), true)
}
export async function attachDownload(core: PassCore, vaultId: string, itemId: string, attachmentId: string): ReturnType<PassApi['attachDownload']> {
  return w(core).attachDownload(vaultId, itemId, attachmentId)
}
export async function attachDelete(core: PassCore, vaultId: string, itemId: string, attachmentId: string): ReturnType<PassApi['attachDelete']> {
  return serialise(core, () => w(core).attachDelete(vaultId, itemId, attachmentId), true)
}
export async function usage(core: PassCore): ReturnType<PassApi['usage']> {
  const u = await w(core).usage()
  return { used: u.used, limit: u.quota }
}
