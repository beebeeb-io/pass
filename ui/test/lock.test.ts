import { expect, test } from 'bun:test'
import { Pass } from '../src/pass/index.ts'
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
      updateVaultMeta: async () => 1, signOutRemote: async () => {}, async unlockWithRecoveryPhrase() {}, unlockSealed() {},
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

test('0 = never: the env is told 0 (no lock alarm, keep-alive stays), never cancelLock; >0 schedules', async () => {
  const { core, sched, cancels } = setup({})
  armAutoLock(core, 0)
  expect(sched).toEqual([0])
  expect(cancels()).toBe(0)
  armAutoLock(core, 15)
  expect(sched).toEqual([0, 15])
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

import { signOut } from '../src/pass/auth.ts'

function offlineSetup(online: boolean, snap?: Uint8Array) {
  const s = setup({ session: new Uint8Array([1]), ...(snap ? { snapshot: snap } : {}) })
  let loaded: Uint8Array | undefined
  let saves = 0
  const mk = async (): Promise<SessionLike> => {
    let unlocked = false
    return {
      listVaults: async () => [], pullItems: async () => ({ items: [] }), saveItem: async () => { saves++; return 1 }, deleteItem: async () => 1,
      createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {}, signOut() {},
      lock: () => void (unlocked = false), isSignedIn: () => true, isUnlocked: () => unlocked, isOnline: () => online,
      sealSession: () => new Uint8Array([9]), unlockPassword: async () => { unlocked = true },
      travelSet: async () => {}, snapshotExport: () => new Uint8Array([7, 7]), snapshotLoad: (b: Uint8Array) => { loaded = b },
    } as unknown as SessionLike
  }
  s.core.env.makeSession = mk
  return { ...s, loaded: () => loaded, saves: () => saves }
}

test('offline password unlock loads the snapshot and the session is read-only', async () => {
  const t = offlineSetup(false, new Uint8Array([1, 2, 3]))
  expect(await unlockPassword(t.core, 'pw')).toBe('signed_in')
  expect(t.loaded()).toEqual(new Uint8Array([1, 2, 3]))
  await expect(t.core.s().pullItems('v', 0)).resolves.toBeDefined() // the list reads
  await expect(t.core.s().saveItem('v', 'i', {}, 1)).rejects.toThrow('offline_read_only')
  expect(t.saves()).toBe(0)
  expect(t.local.d.snapshot).toEqual(new Uint8Array([1, 2, 3])) // a read-only copy does not overwrite the last sync
})

test('online: a sync writes the snapshot and nothing is loaded', async () => {
  const t = offlineSetup(true, new Uint8Array([1]))
  await unlockPassword(t.core, 'pw')
  expect(t.loaded()).toBeUndefined()
  await t.core.s().pullItems('v', 0)
  expect(t.local.d.snapshot).toEqual(new Uint8Array([7, 7]))
  await t.core.s().saveItem('v', 'i', {}, 1)
  expect(t.saves()).toBe(1)
})

test('sign-out wipes the snapshot', async () => {
  const t = offlineSetup(true, new Uint8Array([1]))
  await unlockPassword(t.core, 'pw')
  await signOut(t.core)
  expect('snapshot' in t.local.d).toBe(false)
})

test('turning travel mode on wipes the snapshot', async () => {
  const t = offlineSetup(true, new Uint8Array([1]))
  await unlockPassword(t.core, 'pw')
  await t.core.s().travelSet!(true)
  expect('snapshot' in t.local.d).toBe(false)
})

test('a lock through Pass.lock after a sign-in gives no reload reason; a page started locked still does', async () => {
  const { core } = setup({})
  expect((await lockInfo(core)).lockReason).toBe('reload')
  const p = new Pass(core.env)
  ;(p as any).core.session = await core.env.makeSession({} as any)
  await (p as any).core.session.unlockPassword!(new Uint8Array(), 'pw', new Uint8Array(), 'd')
  await p.lock()
  expect((await lockInfo((p as any).core)).lockReason).toBeUndefined()
})
