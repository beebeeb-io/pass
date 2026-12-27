import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { OwnSessionUnopened, resumeFromDesktop } from '../src/pass/desktop.ts'
import { SessionEnded } from '../src/pass/lock.ts'
import type { DesktopPairLike, Env, SessionLike } from '../src/pass/types.ts'

const SEALED = new Uint8Array([7, 7])
const NEW_SEALED = new Uint8Array([8])
function setup(resume: (args: unknown[]) => Promise<void>) {
  const d: Record<string, any> = { email: 'a@b.c', device_id: 'dev', session: SEALED, sealed: new Uint8Array([1]) }
  const calls: unknown[][] = []
  let unlocked = false
  const fake = {
    isUnlocked: () => unlocked, isSignedIn: () => unlocked, lock: () => void (unlocked = false), signOut: () => {}, free: () => {},
    resumeFromDesktop: async (...a: unknown[]) => { calls.push(a); await resume(a); unlocked = true },
    sealSession: () => NEW_SEALED, registerDevice: async () => NEW_SEALED, listVaults: async () => [],
  } as unknown as SessionLike
  const env = {
    local: { get: async (k: string[]) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i: any) => void Object.assign(d, i), remove: async (k: string[]) => void k.forEach((x) => delete d[x]) },
    fetch: (async () => new Response('{}')) as any, makeSession: async () => fake, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
  } as unknown as Env
  const core = new PassCore(env)
  return { core, d, calls, fake }
}
const pair = {} as DesktopPairLike

test('resume adopts the session and writes the sealed session', async () => {
  const { core, d, calls } = setup(async () => {})
  await resumeFromDesktop(core, pair)
  expect(calls[0]).toEqual([pair, SEALED, 'dev', 'a@b.c'])
  expect(core.session).toBeTruthy() // a watch() proxy around `fake`, not `fake` itself
  expect(core.session!.isUnlocked()).toBe(true)
  expect(d.session).toEqual(NEW_SEALED)
})

test('other_account leaves the Pass locked and the KV unchanged', async () => {
  const { core, d } = setup(async () => { throw new Error('other_account') })
  const before = structuredClone(d)
  await expect(resumeFromDesktop(core, pair)).rejects.toThrow('other_account')
  expect(core.session).toBeFalsy()
  expect(d).toEqual(before)
})

test('session_ended removes session and throws SessionEnded', async () => {
  const { core, d } = setup(async () => { throw new Error('session_ended') })
  await expect(resumeFromDesktop(core, pair)).rejects.toBeInstanceOf(SessionEnded)
  expect('session' in d).toBe(false)
  expect(d.sealed).toBeDefined()
  expect(core.session).toBeFalsy()
})

test('own_session_unopened drops the stale session and throws OwnSessionUnopened', async () => {
  const { core, d } = setup(async () => { throw new Error('own_session_unopened') })
  await expect(resumeFromDesktop(core, pair)).rejects.toMatchObject({ message: 'own_session_unopened', name: 'Error' })
  await expect(resumeFromDesktop(core, pair)).rejects.toBeInstanceOf(OwnSessionUnopened)
  expect('session' in d).toBe(false)
  expect(d.sealed).toBeDefined()
  expect(core.session).toBeFalsy()
})
