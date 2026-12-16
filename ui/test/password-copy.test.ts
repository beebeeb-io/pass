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

/** A fake wasm session. `server.pw` is the account password; `server.copy` whether the server holds a copy (opens with that password). */
function env(server: { pw: string; copy: boolean; offline?: boolean; ensureFails?: boolean; current?: string }) {
  const local = kv()
  const calls = { ensure: [] as string[], open: 0, registered: 0 }
  const fake = (): SessionLike => {
    let signed = false, unlocked = false
    return {
      createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1,
      signOutRemote: async () => {},
      signIn: async (_e, pw) => { if (pw !== server.pw) throw new Error('invalid_credentials'); signed = true; return 'signed_in' },
      verifySecondFactor: async () => {},
      unlockWithRecoveryPhrase: async (ph) => { if (ph !== PHRASE) throw new Error('bad phrase'); unlocked = true },
      unlockSealed: (b, pw) => { if (new TextDecoder().decode(b) !== `sealed:${pw}`) throw new Error('wrong_password'); unlocked = true },
      unlockPassword: async (b, pw) => { if (pw !== server.pw) throw new Error('invalid_credentials'); if (new TextDecoder().decode(b) !== `sealed:${pw}`) throw new Error('wrong_password'); signed = true; unlocked = true },
      openPasswordCopy: async (pw) => {
        calls.open++
        if (server.offline) throw new Error('offline')
        if (!server.copy || pw !== server.pw) return false
        unlocked = true
        return true
      },
      sealUnlocked: (pw) => new TextEncoder().encode(`sealed:${pw}`),
      ensurePasswordCopy: async (pw) => { calls.ensure.push(pw); if (server.ensureFails) throw new Error('offline') },
      registerDevice: async () => { calls.registered++; return new Uint8Array([1]) }, sealSession: () => new Uint8Array([9]),
      lock: () => void (unlocked = false), signOut: () => { signed = false; unlocked = false },
      isSignedIn: () => signed, isUnlocked: () => unlocked,
      listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'Personal', icon: '' }],
      pullItems: async () => ({ revision: 1, items: [] }), saveItem: async () => 1, deleteItem: async () => 1,
    }
  }
  const e: Env = { local, fetch: (async () => new Response('{}')) as any, makeSession: async () => fake(), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    sealMasterKey: async (_ph, pw) => new TextEncoder().encode(`sealed:${pw}`) }
  return { e, local, calls }
}

test('stale sealed key plus a server copy opens with no phrase', async () => {
  const s = { pw: 'old', copy: false }
  const { e, local } = env(s)
  const p = new Pass(e)
  await p.signIn('a@b.c', 'old'); await p.unlockWithPhrase(PHRASE, 'old')
  await p.lock()
  s.pw = 'new'; s.copy = true // changed elsewhere, the copy is there
  expect(await p.signIn('a@b.c', 'new')).toBe('signed_in')
  expect(await p.state()).toBe('unlocked')
  expect(await p.staleKey()).toBe(false)
  expect(await p.needsPhrase()).toBe(false)
  expect(new TextDecoder().decode(Uint8Array.from(atob(local.d.sealed.b64), (c) => c.charCodeAt(0)))).toBe('sealed:new') // sealed under the new password
})

test('a device with no sealed key opens from the copy', async () => {
  const { e, local } = env({ pw: 'pw', copy: true })
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw')
  expect(await p.state()).toBe('unlocked')
  expect(local.d.sealed).toBeDefined()
})

test('no copy gives the phrase step as today', async () => {
  const s = { pw: 'old', copy: false }
  const { e, local } = env(s)
  const p = new Pass(e)
  await p.signIn('a@b.c', 'old'); await p.unlockWithPhrase(PHRASE, 'old')
  await p.lock()
  s.pw = 'new'
  await p.signIn('a@b.c', 'new')
  expect(await p.state()).toBe('locked')
  expect(local.d.sealed).toBeUndefined()
  expect(await p.staleKey()).toBe(true)
  expect(await p.needsPhrase()).toBe(true)
})

test('offline copy read: the phrase step, no error', async () => {
  const { e } = env({ pw: 'pw', copy: true, offline: true })
  const p = new Pass(e)
  expect(await p.signIn('a@b.c', 'pw')).toBe('signed_in')
  expect(await p.needsPhrase()).toBe(true)
})

test('ensure runs once per password unlock, and its failure is silent', async () => {
  const { e, calls } = env({ pw: 'pw', copy: false, ensureFails: true })
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw'); await p.unlockWithPhrase(PHRASE, 'pw')
  await flush()
  expect(calls.ensure).toEqual(['pw']) // the phrase unlock
  await p.lock()
  await p.unlock('pw') // local unlock: sealed opens
  await flush()
  expect(calls.ensure).toEqual(['pw', 'pw'])
  expect(await p.state()).toBe('unlocked') // the rejected ensure never failed the unlock
})

test('ensure does not run when the copy itself opened the vault', async () => {
  const { e, calls } = env({ pw: 'pw', copy: true })
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw')
  await flush()
  expect(calls.ensure).toEqual([])
})
