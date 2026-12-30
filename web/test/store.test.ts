import 'fake-indexeddb/auto'
import { expect, test, beforeEach } from 'bun:test'
import { allowed, check, idbKV, wipe, wipeKeys } from '../src/store.ts'

beforeEach(() => wipe())

test('round trip incl. bytes, keys', async () => {
  const kv = idbKV()
  const bytes = new Uint8Array([1, 2, 3, 255])
  await kv.set!({ email: 'a@b.c', sealed: bytes, theme: 'dark' })
  const got = await kv.get!(['email', 'sealed', 'pin'])
  expect(got.email).toBe('a@b.c')
  expect(new Uint8Array(got.sealed)).toEqual(bytes)
  expect('pin' in got).toBe(false)
  expect((await kv.keys!()).sort()).toEqual(['email', 'sealed', 'theme'])
  await kv.remove!(['email'])
  expect((await kv.keys!()).sort()).toEqual(['sealed', 'theme'])
})

test('wipe deletes everything', async () => {
  const kv = idbKV()
  await kv.set!({ email: 'a', theme: 'dark' })
  await wipe()
  expect(await kv.keys!()).toEqual([])
})

test('wipeKeys keeps settings only', async () => {
  const kv = idbKV()
  await kv.set!({ email: 'a', session: new Uint8Array(2), theme: 'dark', autoLockMin: 5 })
  await wipeKeys()
  expect((await kv.keys!()).sort()).toEqual(['autoLockMin', 'theme'])
})

test('refuses unknown keys', async () => {
  const kv = idbKV()
  await expect(kv.set!({ token: 'x' })).rejects.toThrow()
  await expect(kv.get!(['master_key'])).rejects.toThrow()
  await expect(kv.remove!(['recent:'])).rejects.toThrow()
  await expect(kv.set!({ 'recent:v1': ['a'] })).rejects.toThrow() // no new writes
  await kv.remove!(['recent:v1']) // an old one can still be swept
  expect(await kv.keys!()).toEqual([])
})

test('several keys are read with one open', async () => {
  const kv = idbKV()
  await kv.set!({ email: 'a@b.c', theme: 'dark', sealed: new Uint8Array([9]) })
  const orig = indexedDB.open.bind(indexedDB)
  let opens = 0
  indexedDB.open = ((...args: Parameters<typeof indexedDB.open>) => { opens++; return orig(...args) }) as typeof indexedDB.open
  try {
    const got = await check(['email', 'theme', 'sealed', 'pin'])
    expect(opens).toBe(1)
    expect(got.email).toBe('a@b.c')
    expect(got.theme).toBe('dark')
    expect(new Uint8Array(got.sealed)).toEqual(new Uint8Array([9]))
    expect('pin' in got).toBe(false)
  } finally {
    indexedDB.open = orig
  }
})

test('allows the non-setting keys of later tasks', async () => {
  for (const k of ['peers', 'ended', 'offer_snooze', 'send_items']) expect(allowed(k)).toBe(true)
  const kv = idbKV()
  await kv.set!({ ended: 1, offer_snooze: 123, send_items: '{}', peers: new Uint8Array([1]) })
  expect((await kv.keys!()).sort()).toEqual(['ended', 'offer_snooze', 'peers', 'send_items'])
  expect(allowed('token')).toBe(false)
})
