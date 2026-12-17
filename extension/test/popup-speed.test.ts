import { expect, test } from 'bun:test'
import { createReadCache } from '../src/worker-cache.ts'

const popup = { id: 'x', url: 'chrome-extension://x/popup.html' }
function rig(refreshMs = 10, staleMs = 0) {
  const calls: string[] = []
  let n = 0
  const c = createReadCache((m, _s, send) => { calls.push(m.op); const v = ++n; setTimeout(() => send({ ok: true, value: v }), 1); return true }, (s) => s === popup, { refreshMs, staleMs })
  const ask = (op: string, s: any = popup, args: unknown[] = []) => new Promise<any>((r) => c.onMessage({ t: 'popup', op, args }, s, r))
  return { c, calls, ask }
}
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms))

test('a repeat read is answered from the cache and refreshed once, after the quiet moment', async () => {
  const { calls, ask } = rig()
  expect((await ask('items', popup, ['v1'])).value).toBe(1)
  expect((await ask('items', popup, ['v1'])).value).toBe(1)
  expect((await ask('items', popup, ['v1'])).value).toBe(1)
  expect(calls).toEqual(['items']) // nothing queued behind the hits yet
  await wait(40)
  expect(calls).toEqual(['items', 'items']) // one refresh for the three hits
  expect((await ask('items', popup, ['v1'])).value).toBe(2)
})

test('a young reply is served without any refresh', async () => {
  const { calls, ask } = rig(5, 60_000)
  await ask('vaults'); await ask('vaults'); await wait(30)
  expect(calls).toEqual(['vaults'])
})

test('lock, writes and a page save drop the cache; neutral ops and non-popup senders do not use it', async () => {
  const { c, ask, calls } = rig(1000)
  await ask('vaults'); expect(c.size()).toBe(1)
  await ask('state'); await ask('leave'); await ask('touch'); await ask('getSetting'); expect(c.size()).toBe(1)
  await ask('saveItem'); expect(c.size()).toBe(0)
  await ask('vaults'); c.onMessage({ t: 'save' }, { id: 'x' }, () => undefined); expect(c.size()).toBe(0)
  await ask('vaults'); await ask('lock'); expect(c.size()).toBe(0)
  await ask('items', { id: 'other' }); expect(c.size()).toBe(0) // a content script is never served or filled
  expect(calls.filter((x) => x === 'vaults').length).toBe(3)
})

test('a reply that was in flight when the cache was dropped is not stored', async () => {
  const { c, ask } = rig(1000)
  const p = ask('vaults')
  c.clear()
  await p
  expect(c.size()).toBe(0)
})
