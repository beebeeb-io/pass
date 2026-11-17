import 'fake-indexeddb/auto'
import { expect, test, beforeEach } from 'bun:test'
import { idbKV, wipe, wipeKeys } from '../src/store.ts'

beforeEach(() => wipe())

test('round trip incl. bytes, keys', async () => {
  const kv = idbKV()
  const bytes = new Uint8Array([1, 2, 3, 255])
  await kv.set!({ email: 'a@b.c', sealed: bytes, 'recent:x': 1 })
  const got = await kv.get!(['email', 'sealed', 'pin'])
  expect(got.email).toBe('a@b.c')
  expect(new Uint8Array(got.sealed)).toEqual(bytes)
  expect('pin' in got).toBe(false)
  expect((await kv.keys!()).sort()).toEqual(['email', 'recent:x', 'sealed'])
  await kv.remove!(['email'])
  expect((await kv.keys!()).sort()).toEqual(['recent:x', 'sealed'])
})

test('wipe deletes everything', async () => {
  const kv = idbKV()
  await kv.set!({ email: 'a', theme: 'dark' })
  await wipe()
  expect(await kv.keys!()).toEqual([])
})

test('wipeKeys keeps settings only', async () => {
  const kv = idbKV()
  await kv.set!({ email: 'a', session: new Uint8Array(2), theme: 'dark', autoLockMin: 5, 'recent:1': 1 })
  await wipeKeys()
  expect((await kv.keys!()).sort()).toEqual(['autoLockMin', 'theme'])
})

test('refuses unknown keys', async () => {
  const kv = idbKV()
  await expect(kv.set!({ token: 'x' })).rejects.toThrow()
  await expect(kv.get!(['master_key'])).rejects.toThrow()
  await expect(kv.remove!(['recent:'])).rejects.toThrow()
  expect(await kv.keys!()).toEqual([])
})
