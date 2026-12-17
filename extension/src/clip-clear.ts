// Clipboard clear that survives the Firefox event page being suspended: the deadline and a hash of the copied text
// (never the text) live in storage.session, and a browser alarm fires it. A wake past the deadline clears too.
export const CLIP_ALARM = 'clip-clear'
const KEY = 'clip_clear'
export const CLIP_MS = 30_000

type Rec = { at: number; h: string; w: number }
export interface ClipDeps {
  store: { get(k: string): Promise<Record<string, unknown>>; set(o: Record<string, unknown>): Promise<void>; remove(k: string): Promise<void> }
  alarms: { create(n: string, o: { when: number }): void; clear(n: string): void }
  clip: { readText?(): Promise<string>; writeText(t: string): Promise<void> }
  now?: () => number
}

async function hash(t: string): Promise<string> {
  const d = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(t))
  return Array.from(new Uint8Array(d), (b) => b.toString(16).padStart(2, '0')).join('')
}

export function createClipClear(d: ClipDeps) {
  const now = d.now ?? Date.now
  async function run(): Promise<void> {
    const rec = (await d.store.get(KEY))[KEY] as Rec | undefined
    if (!rec) return
    if (now() < rec.at) { d.alarms.create(CLIP_ALARM, { when: rec.at }); return } // woken early: re-arm
    await d.store.remove(KEY)
    d.alarms.clear(CLIP_ALARM)
    // Where the clipboard can be read (Chrome's offscreen document) clear only a copy that is still ours; where it cannot (Firefox), a user copy has already dropped the record.
    if (d.clip.readText) { try { if ((await hash(await d.clip.readText())) !== rec.h) return } catch { /* unreadable: clear on the deadline */ } }
    await d.clip.writeText('').catch(() => undefined)
  }
  return {
    /** Arm the 30 s clear for a secret. A non-secret (username, email, website) is never cleared, and it replaces the clipboard, so a pending clear of an earlier secret is dropped. */
    async schedule(text: string, secret = true): Promise<void> {
      if (!secret) { await d.store.remove(KEY); d.alarms.clear(CLIP_ALARM); return }
      const at = now() + CLIP_MS
      await d.store.set({ [KEY]: { at, h: await hash(text), w: now() } satisfies Rec })
      d.alarms.create(CLIP_ALARM, { when: at })
    },
    /** The user copied something on a page at `when`: if that is after our write, the clipboard is theirs, so drop the pending clear. */
    async userCopied(when: number = now()): Promise<void> {
      const rec = (await d.store.get(KEY))[KEY] as Rec | undefined
      if (!rec || when < rec.w) return
      await d.store.remove(KEY)
      d.alarms.clear(CLIP_ALARM)
    },
    /** The alarm fired, or the worker woke: clear if the deadline has passed. */
    run,
  }
}

export interface OffscreenApi {
  has(): Promise<boolean>
  create(): Promise<void>
  close(): Promise<void>
  send(op: 'write' | 'read', text?: string): Promise<{ ok: boolean; text?: string } | undefined>
}
/** One offscreen operation at a time (two overlapping ones would race createDocument and lose a copy); the document is closed after each. */
export function createOffscreenOps(a: OffscreenApi) {
  let tail: Promise<unknown> = Promise.resolve()
  return (op: 'write' | 'read', text?: string): Promise<string> => {
    const run = async () => {
      try {
        if (!(await a.has())) await a.create()
        const r = await a.send(op, text)
        if (!r?.ok) throw new Error('clipboard')
        return r.text ?? ''
      } finally { await a.close().catch(() => undefined) }
    }
    const p = tail.then(run, run)
    tail = p.catch(() => undefined)
    return p
  }
}
