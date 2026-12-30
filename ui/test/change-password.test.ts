import { expect, test } from 'bun:test'
import { Pass } from '../src/pass.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'

const PHRASE = 'one two three'
const kv = (): KV & { d: Record<string, any> } => {
  const d: Record<string, any> = {}
  return { d, get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]), keys: async () => Object.keys(d) }
}
const flush = () => new Promise((r) => setTimeout(r, 5))

function env(opts: { changeFails?: string; registerFails?: boolean } = {}) {
  const local = kv()
  const calls = { change: [] as any[], registered: 0 }
  const fake = (): SessionLike => {
    let signed = false, unlocked = false
    return {
      createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
      signIn: async () => { signed = true; return 'signed_in' }, verifySecondFactor: async () => {},
      unlockWithRecoveryPhrase: async () => { unlocked = true },
      unlockSealed: () => { unlocked = true },
      changePassword: async (c, n, o) => {
        calls.change.push([c, n, o])
        if (opts.changeFails) throw new Error(opts.changeFails)
        return { sealed: new TextEncoder().encode('blob-new'), othersEnded: o }
      },
      registerDevice: async () => { calls.registered++; if (opts.registerFails && calls.registered > 1) throw new Error('offline'); return new Uint8Array([1]) },
      sealSession: () => new Uint8Array([calls.registered]),
      lock: () => void (unlocked = false), signOut: () => { signed = false; unlocked = false },
      isSignedIn: () => signed, isUnlocked: () => unlocked,
      listVaults: async () => [], pullItems: async () => ({ revision: 1, items: [] }), saveItem: async () => 1, deleteItem: async () => 1,
    }
  }
  const e: Env = { local, fetch: (async () => new Response('{}')) as any, makeSession: async () => fake(), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    sealMasterKey: async () => new TextEncoder().encode('blob-old') }
  return { e, local, calls }
}
const open = async (p: Pass) => { await p.signIn('a@b.c', 'old'); await p.unlockWithPhrase(PHRASE, 'old') }
const dec = (sealed: any) => new TextDecoder().decode(Uint8Array.from(atob(sealed.b64), (c) => c.charCodeAt(0)))

test('a change stores the new blob, registers the device again, re-seals the session, keeps pin and passkey', async () => {
  const { e, local, calls } = env()
  const p = new Pass(e)
  await open(p)
  local.d.pin = { v: 1 }; local.d.passkey = { record: 1, credentialId: 'c' }
  const before = calls.registered
  expect(await p.changePassword!('old', 'new', true)).toBe(true)
  expect(calls.change).toEqual([['old', 'new', true]])
  expect(dec(local.d.sealed)).toBe('blob-new')
  expect(calls.registered).toBe(before + 1)
  expect(local.d.session).toEqual(new Uint8Array([before + 1]))
  expect(local.d.pin).toEqual({ v: 1 })
  expect(local.d.passkey).toEqual({ record: 1, credentialId: 'c' })
})

test('a failed change leaves sealed as it was and keeps core\'s code', async () => {
  const { e, local, calls } = env({ changeFails: 'wrong_password' })
  const p = new Pass(e)
  await open(p)
  const sealed = local.d.sealed
  await expect(p.changePassword!('x', 'new', false)).rejects.toThrow('wrong_password')
  expect(local.d.sealed).toBe(sealed)
  expect(dec(local.d.sealed)).toBe('blob-old')
  expect(calls.registered).toBe(1)
})

test('a registration failure after the change is a notice, never a failed change', async () => {
  const { e, local } = env({ registerFails: true })
  const p = new Pass(e)
  await open(p)
  await p.changePassword!('old', 'new', false) // resolves
  expect(dec(local.d.sealed)).toBe('blob-new')
})
