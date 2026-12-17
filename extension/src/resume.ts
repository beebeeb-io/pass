// Session resume (44): keeps the unlocked session across a dead or restarted worker, and (with a server share) across a browser
// restart, for the time the user chose. The key rule is core's: this file only moves two opaque records and a deadline.
//  - memory record  chrome.storage.session  { r, blob (no share), until }   gone with the browser
//  - disk record    chrome.storage.local    { r: local part (not r), blob (needs the server's share), until }   a copied profile alone cannot open it:
//    the share is released by the server only while the device row stands (sign-out elsewhere, device removed: it is gone)
// Wiped on every lock, sign-out, install/update and once until passes. Never logged.
import { BROWSER_CLOSE_MIN, IMMEDIATE_LOCK_MIN } from '../../ui/src/pass/types.ts'

export const MEM_KEY = 'resume:mem'
export const DISK_KEY = 'resume:disk'
export const REFRESH_MS = 10_000

export type Rec = { r: string; blob: string; until: number }
type Area = { get(k: string | string[]): Promise<Record<string, unknown>>; set(i: Record<string, unknown>): Promise<void>; remove(k: string | string[]): Promise<void> }
export interface ResumePass {
  state(): Promise<string>
  autoLockMinutes(): Promise<number>
  exportResume(): Promise<{ r: string; mem: string; disk?: string; local?: string } | undefined>
  /** Best effort: the server forgets the device's share now (an old 30-day one must not outlive a shorter setting). */
  resumeRemove(): Promise<void>
  resumeFrom(rec: { r: string; blob: string }): Promise<'ok' | 'gone' | 'retry'>
}
export interface ResumeOps {
  pass: ResumePass
  mem: Area
  disk: Area
  now?: () => number
  /** Re-arms the lock for what is left (minutes). */
  rearm: (minutes: number) => void
}

export function createResume(o: ResumeOps) {
  const now = o.now ?? Date.now
  let lastWrite = 0
  let lastExport = 0 // when the server last got a deadline for the share (81)
  let lastMin: number | undefined // the stay-unlocked time the server deadline was set for
  let busy = false
  let epoch = 0 // bumped by wipe: a write that started before a lock must not put a record back

  async function load(): Promise<{ rec: Rec; from: 'mem' | 'disk' } | undefined> {
    for (const [from, area, key] of [['mem', o.mem, MEM_KEY], ['disk', o.disk, DISK_KEY]] as const) {
      try {
        const v = (await area.get(key))[key] as Rec | undefined
        if (v && typeof v.r === 'string' && typeof v.blob === 'string' && typeof v.until === 'number') return { rec: v, from }
      } catch { /* area unavailable */ }
    }
    return undefined
  }

  /** Every lock, sign-out, install/update, and once until passes. */
  async function wipe(): Promise<void> {
    epoch++
    lastWrite = 0
    lastExport = 0
    lastMin = undefined
    await Promise.all([o.mem.remove(MEM_KEY).catch(() => undefined), o.disk.remove(DISK_KEY).catch(() => undefined)])
  }

  /** Worker start: unlock silently while now < until, and re-arm the lock for what is left. */
  async function start(): Promise<'resumed' | 'none' | 'wiped' | 'kept'> {
    const hit = await load()
    if (!hit) return 'none'
    if (now() >= hit.rec.until) { await wipe(); return 'wiped' }
    if ((await o.pass.state()) === 'unlocked') return 'none'
    const out = await o.pass.resumeFrom({ r: hit.rec.r, blob: hit.rec.blob })
    if (out === 'gone') { await wipe(); return 'wiped' }
    if (out === 'retry') return 'kept'
    o.rearm(Math.max((hit.rec.until - now()) / 60_000, 0.5))
    // The next touch writes fresh records (a new secret and share), so a resume never leaves an old pair behind.
    return 'resumed'
  }

  /** On touch (throttled ~10 s): write the records after an unlock, refresh until after that. */
  async function touch(): Promise<void> {
    if (busy || now() - lastWrite < REFRESH_MS) return
    busy = true
    const my = epoch
    try {
      if ((await o.pass.state()) !== 'unlocked') return
      const min = await o.pass.autoLockMinutes()
      const changed = min !== lastMin // a new setting (or the first touch of this worker): act at once, not a quarter of the time later
      if (min <= IMMEDIATE_LOCK_MIN) { await wipe(); await o.pass.resumeRemove().catch(() => undefined); return }
      // Browser closes keeps nothing on disk: the old share (written under a longer time) goes now, so a copied profile opens nothing.
      if (min === BROWSER_CLOSE_MIN && changed) { await o.disk.remove(DISK_KEY).catch(() => undefined); await o.pass.resumeRemove().catch(() => undefined) }
      const until = now() + min * 60_000
      const have = await load()
      // The server keeps the share only for the chosen time from its last export (81), so an active session exports again (new
      // secret and share, a fresh server deadline) once a quarter of the time has passed; in between only the local until moves.
      const stale = changed || now() - lastExport >= min * 15_000
      if (have && have.from === 'mem' && lastWrite > 0 && !stale) {
        // refresh the deadline in place (both records)
        const bump = async (area: Area, key: string) => {
          const v = (await area.get(key))[key] as Rec | undefined
          if (v && my === epoch) await area.set({ [key]: { ...v, until } })
        }
        await Promise.all([bump(o.mem, MEM_KEY), bump(o.disk, DISK_KEY)])
      } else {
        const ex = await o.pass.exportResume()
        if (!ex || my !== epoch || (await o.pass.state()) !== 'unlocked') return
        await o.mem.set({ [MEM_KEY]: { r: ex.r, blob: ex.mem, until } satisfies Rec })
        // The disk record holds the local part, never r (r stays in memory): its blob opens only with the server's share too.
        if (ex.disk && ex.local) await o.disk.set({ [DISK_KEY]: { r: ex.local, blob: ex.disk, until } satisfies Rec })
        else await o.disk.remove(DISK_KEY)
      }
      lastWrite = now()
      if (lastExport === 0 || stale) { lastExport = lastWrite; lastMin = min }
    } catch { /* best effort: no record just means a lock after a restart */ } finally { busy = false }
  }

  /** The stay-unlocked setting was just changed: write the records for the new time now, past the 10 s throttle (81). */
  async function settingChanged(): Promise<void> {
    for (let i = 0; busy && i < 100; i++) await new Promise((ok) => setTimeout(ok, 50))
    lastWrite = 0
    await touch()
  }

  return { start, touch, wipe, load, settingChanged }
}
