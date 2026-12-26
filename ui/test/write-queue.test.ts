import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { createQueue, serialise } from '../src/pass/items.ts'
import { lockInfo } from '../src/pass/lock.ts'
import type { Env, SessionLike } from '../src/pass/types.ts'

test('runs in order, one in flight', async () => {
  const q = createQueue()
  let live = 0, max = 0
  const log: number[] = []
  const job = (n: number, ms: number) => q(async () => { live++; max = Math.max(max, live); await new Promise((r) => setTimeout(r, ms)); live--; log.push(n); return n })
  const r = await Promise.all([job(1, 15), job(2, 1), job(3, 5)])
  expect(r).toEqual([1, 2, 3]); expect(log).toEqual([1, 2, 3]); expect(max).toBe(1)
})
test('an error does not stall the queue', async () => {
  const q = createQueue()
  const a = q(async () => { throw new Error('x') })
  const b = q(async () => 'ok')
  await expect(a).rejects.toThrow('x')
  expect(await b).toBe('ok')
})

function open() {
  const d: Record<string, any> = { email: 'a@b.c', sealed: { email: 'a@b.c', b64: '' }, session: new Uint8Array([1]) }
  const core = new PassCore({
    local: { get: async (k: string[]) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i: any) => void Object.assign(d, i), remove: async (k: string[]) => void k.forEach((x) => delete d[x]) },
    fetch: (async () => new Response('{}')) as any, makeSession: async () => ({}), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
  } as unknown as Env)
  core.session = { isUnlocked: () => true, isSignedIn: () => true, signOut() {}, free() {} } as unknown as SessionLike
  return core
}
const refused = async () => { throw new Error('http 401') }

test('a write that met the ended session is said on the lock screen, a read is not', async () => {
  const w = open()
  await expect(serialise(w, refused, true)).rejects.toThrow('http 401')
  expect(w.session).toBeUndefined()
  expect(await lockInfo(w)).toMatchObject({ sessionEnded: true, ended: true, lost: true })
  const r = open()
  await expect(serialise(r, refused)).rejects.toThrow('http 401')
  expect(await lockInfo(r)).toMatchObject({ sessionEnded: true, ended: true, lost: false })
})

test('a write that fails right after another call met the end is lost too', async () => {
  const core = open()
  let fail = (_e: Error) => {}
  const write = serialise(core, () => new Promise<void>((_ok, no) => { fail = no }), true)
  await serialise(core, refused).catch(() => undefined)
  fail(new Error('wrong_state'))
  await write.catch(() => undefined)
  expect((await lockInfo(core)).lost).toBe(true)
})

test('a write that a lock stopped is said on the lock screen; a read is not', async () => {
  const stopped = async (write: boolean) => {
    const core = open()
    let fail = (_e: Error) => {}
    const call = serialise(core, () => new Promise<void>((_ok, no) => { fail = no }), write)
    core.dropSession()
    fail(new Error('network: aborted'))
    await call.catch(() => undefined)
    return lockInfo(core)
  }
  expect(await stopped(true)).toMatchObject({ cut: true, lost: false, ended: false })
  expect((await stopped(false)).cut).toBe(false)
})
