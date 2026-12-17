import { expect, test } from 'bun:test'
import { createHeartbeat, HEARTBEAT_MS } from '../src/sw-wake.ts'

test('the tick pings while unlocked and not while locked or signed out', async () => {
  let state = 'unlocked', pings = 0
  const hb = createHeartbeat({ state: async () => state, ping: () => void pings++ })
  expect(await hb.tick()).toBe(true)
  expect(pings).toBe(1)
  for (state of ['locked', 'signed-out']) expect(await hb.tick()).toBe(false)
  expect(pings).toBe(1)
})

test('a failing state read or ping never throws out of the timer', async () => {
  const bad = createHeartbeat({ state: async () => { throw new Error('wasm gone') }, ping: () => undefined })
  expect(await bad.tick()).toBe(false)
  const worse = createHeartbeat({ state: async () => 'unlocked', ping: () => { throw new Error('no api') } })
  expect(await worse.tick()).toBe(false)
})

test('start runs on the interval, once, and stop ends it; the period is under the 30 s idle limit', async () => {
  expect(HEARTBEAT_MS).toBeLessThan(30_000)
  let pings = 0
  const hb = createHeartbeat({ state: async () => 'unlocked', ping: () => void pings++, everyMs: 10 })
  hb.start(); hb.start()
  await new Promise((r) => setTimeout(r, 75))
  hb.stop()
  const n = pings
  expect(n).toBeGreaterThanOrEqual(3)
  expect(n).toBeLessThanOrEqual(8) // one timer, not two
  await new Promise((r) => setTimeout(r, 40))
  expect(pings).toBe(n)
})
