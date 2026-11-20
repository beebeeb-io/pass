import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { lockInfo } from '../src/pass/lock.ts'
import { travelSet } from '../src/pass/travel.ts'
import type { Env, SessionLike } from '../src/pass/types.ts'

function setup(enrollOptions: SessionLike['passkeyEnrollOptions']) {
  const d: Record<string, any> = { email: 'a@b.c', device_id: 'd', passkey: { record: 1, credentialId: 'x' } }
  const log: string[] = []
  const fake = (): SessionLike => {
    let unlocked = true
    return {
      isUnlocked: () => unlocked, lock: () => void (unlocked = false), signOut: () => { unlocked = false; log.push('signOut') }, free: () => void log.push('free'),
      sealSession: () => new Uint8Array([1]), travelSet: async (on: boolean) => void log.push('travel:' + on),
      passkeyEnrollOptions: enrollOptions, passkeyUnlock: async () => {},
    } as unknown as SessionLike
  }
  const env = {
    local: { get: async (k: string[]) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i: any) => void Object.assign(d, i), remove: async (k: string[]) => void k.forEach((x) => delete d[x]) },
    fetch: (async () => new Response('{}')) as any, makeSession: async () => fake(), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    webauthn: { create: async () => ({}), get: async () => ({}) },
  } as unknown as Env
  const core = new PassCore(env)
  core.session = fake()
  return { core, log }
}

test('no passkey offer while wasm says not_implemented', async () => {
  const { core } = setup(async () => { throw new Error('not_implemented') })
  const info = await lockInfo(core)
  expect(info.passkeyAvailable).toBe(false)
})

test('passkey is offered once the wasm call exists', async () => {
  const { core } = setup(async () => '{}')
  expect((await lockInfo(core)).passkeyAvailable).toBe(true)
})

test('travel on locks the session so hidden vault keys leave memory; off does not', async () => {
  const { core, log } = setup(async () => '{}')
  const first = core.session!
  await travelSet(core, true)
  expect(core.session).toBeUndefined()
  expect(first.isUnlocked()).toBe(false)
  expect(log).toContain('travel:true')
  expect(log).toContain('signOut')
  const b = setup(async () => '{}')
  await travelSet(b.core, false, 'tok')
  expect(b.core.session).toBeDefined()
})
