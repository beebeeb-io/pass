import { expect, test } from 'bun:test'
import { allowed, chromeKV } from '../src/chrome-env.ts'

const area = () => {
  const d: Record<string, any> = {}
  return {
    get: async (k: string[] | null) => (k === null ? { ...d } : Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]]))),
    set: async (i: Record<string, any>) => void Object.assign(d, JSON.parse(JSON.stringify(i))),
    remove: async (k: string[]) => void k.forEach((x) => delete d[x]),
  } as unknown as chrome.storage.StorageArea
}

test('allowlist mirrors the web store', () => {
  for (const k of ['email', 'sealed', 'pin', 'passkey', 'snapshot', 'autoLockMin', 'autofill', 'recent:abc']) expect(allowed(k)).toBe(true)
  for (const k of ['token', 'masterKey', 'recent:', 'recovery']) expect(allowed(k)).toBe(false)
})

test('a bare key or token is refused', async () => {
  const kv = chromeKV(area())
  await expect(kv.set({ token: 'x' })).rejects.toThrow('not allowed')
  await expect(kv.get(['masterKey'])).rejects.toThrow('not allowed')
})

test('snapshot bytes survive the JSON store', async () => {
  const kv = chromeKV(area())
  const bytes = Uint8Array.from({ length: 70000 }, (_, i) => i % 256)
  await kv.set({ snapshot: bytes, pin: { v: 1 } })
  const r = await kv.get(['snapshot', 'pin'])
  expect(r.snapshot).toEqual(bytes)
  expect(r.pin).toEqual({ v: 1 })
  expect(await kv.keys!()).toEqual(['snapshot', 'pin'])
})
