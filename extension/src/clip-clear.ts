// Clipboard clear that survives the Firefox event page being suspended: the deadline and a hash of the copied text
// (never the text) live in storage.session, and a browser alarm fires it. A wake past the deadline clears too.
export const CLIP_ALARM = 'clip-clear'
const KEY = 'clip_clear'
export const CLIP_MS = 30_000

type Rec = { at: number; h: string }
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
    try { if ((await hash(await d.clip.readText!())) !== rec.h) return } catch { /* unreadable: clear on the deadline */ }
    await d.clip.writeText('').catch(() => undefined)
  }
  return {
    async schedule(text: string): Promise<void> {
      const at = now() + CLIP_MS
      await d.store.set({ [KEY]: { at, h: await hash(text) } satisfies Rec })
      d.alarms.create(CLIP_ALARM, { when: at })
    },
    /** The alarm fired, or the worker woke: clear if the deadline has passed. */
    run,
  }
}
