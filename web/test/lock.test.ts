import { describe, expect, test, beforeEach, afterEach, jest, setSystemTime } from 'bun:test'

// Minimal DOM stand-ins (bun has no document/window).
const docL = new Map<string, Set<() => void>>()
const winL = new Map<string, Set<() => void>>()
const mk = (m: Map<string, Set<() => void>>) => ({
  addEventListener: (n: string, f: () => void) => { (m.get(n) ?? m.set(n, new Set()).get(n)!).add(f) },
  removeEventListener: (n: string, f: () => void) => { m.get(n)?.delete(f) },
})
const fire = (m: Map<string, Set<() => void>>, n: string) => m.get(n)?.forEach((f) => f())
Object.assign(globalThis, { document: { ...mk(docL), visibilityState: 'visible' }, window: mk(winL) })

const { autoLock, tabSync } = await import('../src/lock.ts')

const MIN = 60_000
describe('autoLock', () => {
  beforeEach(() => { jest.useFakeTimers(); setSystemTime(new Date('2026-01-01T00:00:00Z')) })
  afterEach(() => { jest.useRealTimers() })
  const adv = (ms: number) => { setSystemTime(new Date(Date.now() + ms)); jest.advanceTimersByTime(ms) }

  test('locks at the deadline, not before', () => {
    let n = 0
    const a = autoLock({ onLock: () => n++ })
    a.schedule(5)
    adv(5 * MIN - 1)
    expect(n).toBe(0)
    adv(1)
    expect(n).toBe(1)
    a.dispose()
  })
  test('the 30 day default does not fire at once (setTimeout caps at 2^31-1 ms) and locks at the deadline', () => {
    let n = 0
    const pending: { f: () => void; ms: number }[] = []
    const real = globalThis.setTimeout
    globalThis.setTimeout = ((f: () => void, ms?: number) => { pending.push({ f, ms: ms ?? 0 }); return pending.length as unknown as ReturnType<typeof setTimeout> }) as typeof setTimeout
    const DAY = 24 * 60 * MIN
    try {
      const a = autoLock({ onLock: () => n++ })
      a.schedule(43200)
      expect(pending.length).toBe(1)
      expect(pending[0]!.ms).toBeLessThanOrEqual(2 ** 31 - 1) // a longer delay fires at once
      setSystemTime(new Date(Date.now() + 24 * DAY)) // the first slice ends: not the deadline yet, so it re-arms
      pending[0]!.f()
      expect(n).toBe(0)
      expect(pending.length).toBe(2)
      expect(pending[1]!.ms).toBeLessThanOrEqual(2 ** 31 - 1)
      expect(pending[1]!.ms).toBe(6 * DAY) // what is left of the 30 days
      setSystemTime(new Date(Date.now() + 6 * DAY))
      pending[1]!.f()
      expect(n).toBe(1)
      a.dispose()
    } finally { globalThis.setTimeout = real }
  })
  test('activity pushes the deadline', () => {
    let n = 0
    const a = autoLock({ onLock: () => n++ })
    a.schedule(5)
    adv(4 * MIN)
    a.activity()
    adv(4 * MIN)
    expect(n).toBe(0)
    adv(MIN)
    expect(n).toBe(1)
    a.dispose()
  })
  test('0 never locks', () => {
    let n = 0
    const a = autoLock({ onLock: () => n++ })
    a.schedule(0)
    adv(1000 * MIN)
    a.activity()
    fire(winL, 'focus')
    expect(n).toBe(0)
    a.dispose()
  })
  test('passed deadline locks on visibility and focus (throttled timer)', () => {
    let n = 0
    const a = autoLock({ onLock: () => n++ })
    a.schedule(5)
    setSystemTime(new Date(Date.now() + 6 * MIN)) // timer never ran
    fire(docL, 'visibilitychange')
    expect(n).toBe(1)
    a.schedule(5)
    setSystemTime(new Date(Date.now() + 6 * MIN))
    fire(winL, 'focus')
    expect(n).toBe(2)
    a.dispose()
  })
  test('cancel and dispose stop locking', () => {
    let n = 0
    const a = autoLock({ onLock: () => n++ })
    a.schedule(1)
    a.cancel()
    adv(2 * MIN)
    fire(winL, 'focus')
    expect(n).toBe(0)
    a.dispose()
    expect(winL.get('focus')?.size ?? 0).toBe(0)
  })
})

describe('tabSync', () => {
  const wait = () => new Promise((r) => setTimeout(r, 30))
  test('messages call the right callbacks; junk ignored', async () => {
    const calls: string[] = []
    const rx = tabSync({ onLock: () => calls.push('lock'), onSignedOut: () => calls.push('out'), onUnlocked: () => calls.push('unl') })
    const tx = tabSync({ onLock() {}, onSignedOut() {}, onUnlocked() {} })
    tx.lock(); await wait()
    tx.signedOut(); await wait()
    tx.unlocked(); await wait()
    expect(calls).toEqual(['lock', 'out', 'unl'])
    const raw = new BroadcastChannel('bb-pass')
    for (const j of [null, 'lock', 42, {}, { t: 'nope' }, { t: 1 }, [1]]) raw.postMessage(j)
    await wait()
    expect(calls).toEqual(['lock', 'out', 'unl'])
    raw.close(); tx.close(); rx.close()
  })
  test('a tab that is typing answers, one that is not stays silent', async () => {
    const on = { onLock() {}, onSignedOut() {} }
    const said: unknown[] = []
    const raw = new BroadcastChannel('bb-pass')
    raw.onmessage = (e: MessageEvent) => { if (e.data?.t === 'typing') said.push(e.data) }
    let busy = true
    const other = tabSync({ ...on, isTyping: () => busy })
    const idle = tabSync({ ...on, isTyping: () => false })
    const me = tabSync(on)
    expect(await me.typing()).toBe(true)
    await wait()
    expect(said).toEqual([{ t: 'typing', id: expect.any(String) }]) // one answer, and nothing about the item
    busy = false
    expect(await me.typing()).toBe(false)
    expect(said.length).toBe(1)
    raw.close(); other.close(); idle.close(); me.close()
  })
  test('nobody answers: false', async () => {
    const me = tabSync({ onLock() {}, onSignedOut() {}, isTyping: () => true }) // a tab does not hear itself
    expect(await me.typing()).toBe(false)
    me.close()
  })
})

describe('autoLock: Immediately', () => {
  test('window blur does not lock; a hidden tab does', () => {
    let n = 0
    const a = autoLock({ onLock: () => n++ })
    a.schedule(0.01)
    fire(winL, 'blur')
    expect(n).toBe(0)
    ;(globalThis as any).document.visibilityState = 'hidden'
    fire(docL, 'visibilitychange')
    ;(globalThis as any).document.visibilityState = 'visible'
    expect(n).toBe(1)
    a.dispose()
  })
})
