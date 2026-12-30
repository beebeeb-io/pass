import { expect, test } from 'bun:test'
import { createReadCache } from '../src/worker-cache.ts'

const popup = { id: 'x', url: 'chrome-extension://x/popup.html' }
function rig(refreshMs = 1000, staleMs = 0) {
  const calls: string[] = []
  let n = 0
  const c = createReadCache((m, _s, send) => { calls.push(m.op); const v = ++n; setTimeout(() => send({ ok: true, value: v }), 1); return true }, (s) => s === popup, { refreshMs, staleMs })
  const ask = (op: string, s: any = popup, args: unknown[] = []) => new Promise<any>((r) => c.onMessage({ t: 'popup', op, args }, s, r))
  return { c, calls, ask }
}

test('recordUse drops lastUsed and keeps items', async () => {
  const { c, ask, calls } = rig()
  await ask('vaults'); await ask('items', popup, ['v']); await ask('lastUsed', popup, ['v'])
  expect(c.size()).toBe(3)
  await ask('recordUse', popup, ['v', 'bank', 'shop.example', 1])
  expect(c.size()).toBe(2)
  await ask('items', popup, ['v']); await ask('vaults')
  expect(calls.filter((x) => x === 'items').length).toBe(1)
  expect(calls.filter((x) => x === 'vaults').length).toBe(1)
  await ask('lastUsed', popup, ['v'])
  expect(calls.filter((x) => x === 'lastUsed').length).toBe(2)
})
