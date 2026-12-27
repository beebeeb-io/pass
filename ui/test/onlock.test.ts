import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { Pass } from '../src/pass/index.ts'
import { dropWithoutPersist } from '../src/pass/lock.ts'
import type { Env } from '../src/pass/types.ts'

const env = () => {
  const d: Record<string, any> = {}
  return { local: { get: async (k: string[]) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i: any) => void Object.assign(d, i), remove: async (k: string[]) => void k.forEach((x) => delete d[x]) },
    fetch: (async () => new Response('{}')) as any, makeSession: async () => ({}), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {} } as unknown as Env
}

test('onLock: every subscriber runs on every dropSession, and one that throws stops nothing', () => {
  const core = new PassCore(env())
  const seen: string[] = []
  core.onLock(() => { seen.push('a') })
  core.onLock(() => { throw new Error('boom') })
  core.onLock(() => { seen.push('c') })
  core.dropSession()
  dropWithoutPersist(core) // the cross-tab sign-out path
  expect(seen).toEqual(['a', 'c', 'a', 'c'])
})

test('onLock: Pass.lock and Pass.signOut fire it, also through a reference bound before the subscriber came', async () => {
  const pass = new Pass(env())
  const rawLock = pass.lock.bind(pass) // what the desktop pairing holds
  let n = 0
  pass.onLock(() => { n++ })
  await rawLock(); expect(n).toBe(1)
  await pass.lock(); expect(n).toBe(2)
  await pass.signOut(); expect(n).toBe(3)
})

test('a drop asks the host to stop the requests, after the session is gone and before the subscribers', () => {
  const seen: string[] = []
  const e = env()
  const core = new PassCore(e)
  e.abortRequests = () => { seen.push(core.session ? 'stop, still open' : 'stop') }
  core.session = { isUnlocked: () => true, signOut() {}, free() {} } as any
  core.onLock(() => { seen.push('lock') })
  core.dropSession()
  expect(seen).toEqual(['stop', 'lock'])
})
