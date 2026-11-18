import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { PinGone, PinWrong, SessionEnded, armAutoLock, lock, dropWithoutPersist, unlockWithPin, unlockPassword, lockInfo } from '../src/pass/lock.ts'
import type { Env, KV, SessionLike } from '../src/pass/types.ts'

const kv = (init: Record<string, any> = {}): KV & { d: Record<string, any> } => {
  const d: Record<string, any> = { ...init }
  return { d, get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
const SEALED = { email: 'a@b.c', b64: btoa('sealed') }

function setup(init: Record<string, any>, pinUnlock?: SessionLike['pinUnlock']) {
  const local = kv({ email: 'a@b.c', sealed: SEALED, device_id: 'dev-1', ...init })
  const log: string[] = []
  const sched: number[] = []
  let cancels = 0
  const fake = (): SessionLike => {
    let unlocked = false
    return {
      signIn: async () => 'signed_in', verifySecondFactor: async () => {}, createVault: async () => ({ id: 'v', revision: 1 }),
      updateVaultMeta: async () => 1, signOutRemote: async () => {}, unlockWithRecoveryPhrase() {}, unlockSealed() {},
      listVaults: async () => [], pullItems: async () => ({}), saveItem: async () => 1, deleteItem: async () => 1,
      lock: () => void (unlocked = false), signOut: () => void log.push('signOut'), free: () => void log.push('free'),
      isSignedIn: () => true, isUnlocked: () => unlocked,
      sealSession: (id) => new TextEncoder().encode('blob:' + id),
      attemptState: () => ({ failures: 2, waitUntilMs: 5000 }),
      unlockPassword: async () => { unlocked = true },
      pinUnlock: pinUnlock ?? (async () => { unlocked = true }),
    }
  }
  const env: Env = {
    local, fetch: (async () => new Response('{}')) as any, makeSession: async () => fake(),
    scheduleLock: (m) => void sched.push(m), cancelLock: () => void cancels++, writeClipboard: async () => {},
  }
  return { core: new PassCore(env), local, log, sched, cancels: () => cancels }
}

test('PinGone wipes pin + session but keeps sealed', async () => {
  const { core, local } = setup({ pin: { v: 1 }, session: new Uint8Array([1]) }, async () => { throw new Error('http 410') })
  await expect(unlockWithPin(core, '123456')).rejects.toBeInstanceOf(PinGone)
  expect('pin' in local.d).toBe(false)
  expect('session' in local.d).toBe(false)
  expect(local.d.sealed).toEqual(SEALED)
  expect(local.d.email).toBe('a@b.c')
  expect((await lockInfo(core)).sessionEnded).toBe(true)
})

test('a wrong PIN keeps everything and reports the tries left; a refused session ends it', async () => {
  const a = setup({ pin: { v: 1 }, session: new Uint8Array([1]) }, async () => { throw new Error('{"attempts_left": 2}') })
  const e = await unlockWithPin(a.core, '000000').catch((x) => x)
  expect(e).toBeInstanceOf(PinWrong)
  expect(e.attemptsLeft).toBe(2)
  expect('pin' in a.local.d && 'session' in a.local.d).toBe(true)
  const b = setup({ pin: { v: 1 }, session: new Uint8Array([1]) }, async () => { throw new Error('http 401') })
  await expect(unlockWithPin(b.core, '000000')).rejects.toBeInstanceOf(SessionEnded)
  expect('session' in b.local.d).toBe(false)
  expect('pin' in b.local.d).toBe(true)
})

test('lock drops the session object, keeps sealed and stores the session blob', async () => {
  const { core, local, log } = setup({ session: new Uint8Array([9]) })
  await unlockPassword(core, 'pw')
  expect(core.session?.isUnlocked()).toBe(true)
  await lock(core)
  expect(core.session).toBeUndefined()
  expect(log).toContain('free')
  expect(local.d.sealed).toEqual(SEALED)
  expect(new TextDecoder().decode(local.d.session)).toBe('blob:dev-1')
})

test('0 = never: nothing is scheduled and a pending alarm is cancelled; >0 schedules', async () => {
  const { core, sched, cancels } = setup({})
  armAutoLock(core, 0)
  expect(sched).toEqual([])
  expect(cancels()).toBe(1)
  armAutoLock(core, 15)
  expect(sched).toEqual([15])
})

test('signed-out in another tab: this tab drops its session and leaves the KV empty', async () => {
  const { core, local } = setup({ session: new Uint8Array([9]) })
  await unlockPassword(core, 'pw')
  await local.remove(['sealed', 'session', 'device_id', 'revoke', 'email']) // tab A's sign-out wipe
  dropWithoutPersist(core)
  expect(core.session).toBeUndefined()
  expect(Object.keys(local.d)).toEqual([])
  // the old path would have written them back
  const b = setup({ session: new Uint8Array([9]) })
  await unlockPassword(b.core, 'pw')
  await b.local.remove(['session', 'device_id'])
  await lock(b.core)
  expect('session' in b.local.d).toBe(true)
})
