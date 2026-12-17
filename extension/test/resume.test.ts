import { expect, test } from 'bun:test'
import { createResume, DISK_KEY, MEM_KEY, REFRESH_MS } from '../src/resume.ts'
import { gate } from '../src/resume-gate.ts'

const area = () => {
  const d: Record<string, unknown> = {}
  return { d, get: async (k: string | string[]) => Object.fromEntries((Array.isArray(k) ? k : [k]).filter((x) => x in d).map((x) => [x, d[x]])), set: async (i: Record<string, unknown>) => void Object.assign(d, i), remove: async (k: string | string[]) => void (Array.isArray(k) ? k : [k]).forEach((x) => delete d[x]) }
}
function rig(minutes = 30 * 24 * 60) {
  let t = 1_000_000
  const mem = area(), disk = area()
  const st = { state: 'unlocked', minutes, resumeOut: 'ok' as 'ok' | 'gone' | 'retry', disk: true as boolean, removed: 0, rearmed: [] as number[], resumed: [] as unknown[], n: 0 }
  const pass = {
    state: async () => st.state,
    autoLockMinutes: async () => st.minutes,
    exportResume: async () => ({ r: 'R' + ++st.n, mem: 'M' + st.n, disk: st.disk ? 'D' + st.n : undefined, local: st.disk ? 'L' + st.n : undefined }),
    resumeRemove: async () => void st.removed++,
    resumeFrom: async (rec: unknown) => { st.resumed.push(rec); if (st.resumeOut === 'ok') st.state = 'unlocked'; return st.resumeOut },
  }
  const r = createResume({ pass, mem, disk, now: () => t, rearm: (m) => void st.rearmed.push(m) })
  return { r, mem, disk, st, adv: (ms: number) => void (t += ms), now: () => t }
}

test('first touch after an unlock writes both records with until = now + the chosen time', async () => {
  const x = rig(); await x.r.touch()
  expect(x.mem.d[MEM_KEY]).toEqual({ r: 'R1', blob: 'M1', until: x.now() + 30 * 24 * 3600_000 })
  expect(x.disk.d[DISK_KEY]).toEqual({ r: 'L1', blob: 'D1', until: x.now() + 30 * 24 * 3600_000 })
  expect(JSON.stringify(x.disk.d)).not.toContain('R1') // r itself never reaches the disk
})

test('touches refresh until, throttled to about 10 s, without a new export', async () => {
  const x = rig(15); await x.r.touch()
  x.adv(3000); await x.r.touch()
  expect((x.mem.d[MEM_KEY] as any).until).toBe(1_000_000 + 15 * 60_000) // throttled: unchanged
  x.adv(REFRESH_MS); await x.r.touch()
  expect((x.mem.d[MEM_KEY] as any).until).toBe(x.now() + 15 * 60_000)
  expect((x.mem.d[MEM_KEY] as any).blob).toBe('M1')
})

test('an active session exports again after a quarter of the chosen time so the server deadline moves (81)', async () => {
  const x = rig(60); await x.r.touch()
  expect((x.mem.d[MEM_KEY] as any).blob).toBe('M1')
  x.adv(14 * 60_000); await x.r.touch()
  expect((x.mem.d[MEM_KEY] as any).blob).toBe('M1') // under 15 min: only the local until moves
  x.adv(2 * 60_000); await x.r.touch()
  expect(x.mem.d[MEM_KEY]).toEqual({ r: 'R2', blob: 'M2', until: x.now() + 60 * 60_000 })
  expect(x.disk.d[DISK_KEY]).toEqual({ r: 'L2', blob: 'D2', until: x.now() + 60 * 60_000 })
})

test('a shorter setting re-exports at once with the new time, past the throttle (81)', async () => {
  const x = rig(); await x.r.touch()
  expect((x.disk.d[DISK_KEY] as any).blob).toBe('D1')
  x.adv(2000); x.st.minutes = 15; await x.r.settingChanged()
  expect(x.disk.d[DISK_KEY]).toEqual({ r: 'L2', blob: 'D2', until: x.now() + 15 * 60_000 })
  expect(x.mem.d[MEM_KEY]).toEqual({ r: 'R2', blob: 'M2', until: x.now() + 15 * 60_000 })
})

test('Browser closes drops the disk record and asks the server to forget the share at once (81)', async () => {
  const x = rig(); await x.r.touch()
  x.adv(2000); x.st.minutes = 525600; x.st.disk = false; await x.r.settingChanged()
  expect(x.disk.d[DISK_KEY]).toBeUndefined()
  expect(x.st.removed).toBe(1)
  expect(x.mem.d[MEM_KEY]).toBeDefined() // the memory record still carries a suspended worker
})

test('a server without a share keeps the memory record only', async () => {
  const x = rig(); x.st.disk = false; await x.r.touch()
  expect(x.mem.d[MEM_KEY]).toBeDefined(); expect(x.disk.d[DISK_KEY]).toBeUndefined()
})

test('Immediately keeps no record', async () => {
  const x = rig(0.05); await x.r.touch()
  expect(x.mem.d[MEM_KEY]).toBeUndefined()
})

test('a locked worker writes nothing, and a lock wipes both records', async () => {
  const x = rig(); x.st.state = 'locked'; await x.r.touch()
  expect(x.mem.d[MEM_KEY]).toBeUndefined()
  x.st.state = 'unlocked'; await x.r.touch(); expect(x.mem.d[MEM_KEY]).toBeDefined()
  await x.r.wipe()
  expect(x.mem.d[MEM_KEY]).toBeUndefined(); expect(x.disk.d[DISK_KEY]).toBeUndefined()
})

test('start: a restarted worker resumes before until and re-arms the lock for what is left', async () => {
  const x = rig(60); await x.r.touch()
  x.st.state = 'locked'; x.adv(20 * 60_000)
  expect(await x.r.start()).toBe('resumed')
  expect(x.st.resumed).toEqual([{ r: 'R1', blob: 'M1' }])
  expect(x.st.rearmed[0]).toBeCloseTo(40, 3)
})

test('start: after a browser restart only the disk record is left and it resumes', async () => {
  const x = rig(); await x.r.touch()
  delete x.mem.d[MEM_KEY]; x.st.state = 'locked'
  expect(await x.r.start()).toBe('resumed')
  expect(x.st.resumed).toEqual([{ r: 'L1', blob: 'D1' }])
})

test('start: after until, the records are wiped and nothing resumes', async () => {
  const x = rig(15); await x.r.touch()
  x.st.state = 'locked'; x.adv(15 * 60_000 + 1)
  expect(await x.r.start()).toBe('wiped')
  expect(x.st.resumed).toEqual([]); expect(x.mem.d[MEM_KEY]).toBeUndefined(); expect(x.disk.d[DISK_KEY]).toBeUndefined()
})

test('start: a revoked record (gone) is wiped; an offline one is kept', async () => {
  const x = rig(); await x.r.touch(); x.st.state = 'locked'
  x.st.resumeOut = 'retry'; expect(await x.r.start()).toBe('kept'); expect(x.disk.d[DISK_KEY]).toBeDefined()
  x.st.resumeOut = 'gone'; expect(await x.r.start()).toBe('wiped'); expect(x.disk.d[DISK_KEY]).toBeUndefined()
})

test('a lock during an export leaves no record behind', async () => {
  const x = rig()
  const e = x.r.touch()
  await x.r.wipe() // the lock lands while touch is in flight
  await e
  expect(x.mem.d[MEM_KEY]).toBeUndefined(); expect(x.disk.d[DISK_KEY]).toBeUndefined()
})

test('gate: calls wait for the resume, hooks do not, signOut wipes', async () => {
  const log: string[] = []
  let done!: () => void
  const ready = new Promise<void>((ok) => (done = ok))
  const p = gate({ state: async () => 'unlocked', onLock: (cb: () => void) => void log.push('hook'), signOut: async () => void log.push('out') }, () => ready, (k) => void log.push('wipe-' + k))
  p.onLock(() => {}); expect(log).toEqual(['hook'])
  const s = p.state(); let got = ''; void s.then((v) => (got = v))
  await Promise.resolve(); expect(got).toBe('')
  done(); expect(await s).toBe('unlocked')
  await p.signOut(); expect(log).toEqual(['hook', 'wipe-signOut', 'out'])
})
