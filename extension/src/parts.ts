// Big byte results and uploads, in parts. Chrome refuses a runtime message over 64 MiB, and an attachment may be 100 MiB, so
// the worker holds the bytes (in memory only) under a random id and the page that asked takes or sends them slice by slice.
// A stopped worker has lost them: the next part then answers PARTS_GONE, which remote.ts turns into a plain sentence.
import { PARTS_GONE, PART_BYTES } from './messages.ts'
import type { PartRef, PopupReply } from './messages.ts'
import type { Sender } from './broker.ts'

/** Dropped when the page asks nothing for this long (it was closed). */
export const PART_TTL_MS = 60_000
/** The largest upload the worker makes room for: an attachment is at most 100 MiB, an import file 50 MiB. */
const MAX_UPLOAD = 128 * 1024 * 1024

export function bytesToB64(d: Uint8Array): string {
  let s = ''
  for (let i = 0; i < d.length; i += 0x8000) s += String.fromCharCode(...d.subarray(i, i + 0x8000))
  return btoa(s)
}
/** Decodes into `out` at `at`; returns how many bytes that were. Throws when they do not fit. */
export function b64Into(b64: string, out: Uint8Array, at: number): number {
  const s = atob(b64)
  if (at + s.length > out.length) throw new Error('part too long')
  for (let i = 0; i < s.length; i++) out[at + i] = s.charCodeAt(i)
  return s.length
}

/** One extension page: its document where the browser names it, else its tab and address. */
export const pageOf = (s: Sender): string => s.documentId ?? `${s.tab?.id ?? 'popup'}:${(s.url ?? '').split('#')[0]}`

interface Held { page: string; bytes: Uint8Array; at: number; up: boolean; timer?: ReturnType<typeof setTimeout> }

export function createParts(ttlMs = PART_TTL_MS) {
  const held = new Map<string, Held>()
  let locks = 0
  const drop = (id: string) => {
    const x = held.get(id)
    if (!x) return
    clearTimeout(x.timer)
    held.delete(id)
    x.bytes.fill(0)
  }
  const rearm = (id: string, x: Held) => { clearTimeout(x.timer); x.timer = setTimeout(() => drop(id), ttlMs) }
  const add = (x: Held): string => { const id = crypto.randomUUID(); held.set(id, x); rearm(id, x); return id }
  const gone: PopupReply = { ok: false, error: PARTS_GONE }
  const mine = (id: unknown, page: string, up: boolean): Held | undefined => {
    const x = typeof id === 'string' ? held.get(id) : undefined
    return x && x.page === page && x.up === up ? x : undefined
  }
  return {
    /** Changes with every lock: bytes made before one are never handed out after it. */
    locks: () => locks,
    /** A result for the page: small ones at once, big ones to be taken in parts. The bytes are the holder's from here on. */
    give(bytes: Uint8Array, page: string): PopupReply {
      if (bytes.length <= PART_BYTES) return { ok: true, value: bytesToB64(bytes) }
      return { ok: true, value: null, parts: { id: add({ page, bytes, at: 0, up: false }), size: bytes.length } }
    },
    /** The part ops. They touch no session, so the broker answers them outside its queue: they wait for nothing and hold up nothing. */
    answer(op: string, args: unknown[], page: string): PopupReply {
      const [id, at, data] = args
      if (op === 'partDrop') { if (mine(id, page, false) ?? mine(id, page, true)) drop(id as string); return { ok: true, value: null } }
      if (op === 'partStart') {
        const size = id
        if (typeof size !== 'number' || !Number.isInteger(size) || size <= 0 || size > MAX_UPLOAD) return { ok: false, error: 'bad request' }
        try { return { ok: true, value: add({ page, bytes: new Uint8Array(size), at: 0, up: true }) } } catch { return gone }
      }
      const x = mine(id, page, op === 'partPut')
      if (!x || at !== x.at) return gone
      if (op === 'partPut') {
        try { x.at += b64Into(String(data), x.bytes, x.at) } catch { drop(id as string); return gone }
        rearm(id as string, x)
        return { ok: true, value: null }
      }
      const slice = x.bytes.subarray(x.at, x.at + PART_BYTES)
      const value = bytesToB64(slice)
      x.at += slice.length
      if (x.at >= x.bytes.length) drop(id as string)
      else rearm(id as string, x)
      return { ok: true, value }
    },
    /** The complete bytes of an upload, out of the store; undefined when they are not (all) here. */
    claim(ref: PartRef, page: string): Uint8Array | undefined {
      const x = mine(ref.part, page, true)
      if (!x || x.at !== x.bytes.length) return undefined
      clearTimeout(x.timer)
      held.delete(ref.part)
      return x.bytes
    },
    /** Lock and sign-out. */
    clear() { locks++; for (const id of [...held.keys()]) drop(id) },
    size: () => held.size,
  }
}
export type Parts = ReturnType<typeof createParts>
