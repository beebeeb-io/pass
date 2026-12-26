import { expect, test } from 'bun:test'
import { Pass } from '../src/pass.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'
import { classify, parsePhrase } from '../src/app/auth.ts'

const PHRASE = 'one two three'
const kv = (): KV & { d: Record<string, any> } => {
  const d: Record<string, any> = {}
  return { d, get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]), keys: async () => Object.keys(d) }
}

function env(opts: { remoteRejects?: boolean } = {}) {
  const local = kv()
  const calls = { signOutRemote: 0, revokeWithSecret: 0, broadcast: 0, registered: 0 }
  const fake = (): SessionLike => {
    let signed = false, unlocked = false
    return {
      createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1,
      signOutRemote: async () => { calls.signOutRemote++; if (opts.remoteRejects) throw new Error('offline') },
      signIn: async (_e, pw) => {
        if (pw === 'bad') throw new Error('invalid_credentials') // the server refuses a typo before any key is touched
        signed = true
        return pw === '2fa' ? 'second_factor' : 'signed_in'
      },
      verifySecondFactor: async (c) => { if (c !== '123456') throw new Error('invalid code') },
      unlockWithRecoveryPhrase: async (ph) => { if (ph !== PHRASE) throw new Error('bad phrase'); unlocked = true },
      unlockSealed: (b, pw) => {
        if (new TextDecoder().decode(b) !== `sealed:${pw === '2fa' ? 'pw' : pw}`) throw new Error('wrong_password')
        unlocked = true
      },
      unlockPassword: async (b, pw) => { // the real one: the server refuses a typo, then the sealed key opens
        if (pw === 'bad') throw new Error('invalid_credentials')
        if (new TextDecoder().decode(b) !== `sealed:${pw}`) throw new Error('wrong_password')
        signed = true; unlocked = true
      },
      registerDevice: async () => { calls.registered++; return new Uint8Array([1, 2, 3]) },
      sealSession: () => new Uint8Array([9, 9]),
      lock: () => void (unlocked = false),
      signOut: () => { signed = false; unlocked = false },
      isSignedIn: () => signed, isUnlocked: () => unlocked,
      listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'Personal', icon: '' }],
      pullItems: async () => ({ revision: 1, items: [] }), saveItem: async () => 1, deleteItem: async () => 1,
    }
  }
  const e: Env & { revokeWithSecret: (d: string, s: string) => Promise<void>; broadcast: () => void } = {
    local, fetch: (async () => new Response('{}')) as any, makeSession: async () => fake(),
    scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    sealMasterKey: async (_ph, pw) => new TextEncoder().encode(`sealed:${pw}`),
    revokeWithSecret: async () => { calls.revokeWithSecret++; if (opts.remoteRejects) throw new Error('offline') },
    broadcast: () => void calls.broadcast++,
  }
  return { e, local, calls }
}
const setup = async (p: Pass, pw = 'pw') => { await p.signIn('a@b.c', pw); await p.unlockWithPhrase(PHRASE, pw) }

test('stale key: a server-proven sign-in the sealed key cannot follow discards it and asks the phrase', async () => {
  const { e, local } = env()
  const p = new Pass(e)
  await setup(p)
  await p.lock()
  expect(local.d.sealed).toBeDefined()
  expect(await p.signIn('a@b.c', 'changed-elsewhere')).toBe('signed_in') // the server accepted it
  expect(local.d.sealed).toBeUndefined()
  expect(await p.staleKey()).toBe(true)
  expect(await p.needsPhrase()).toBe(true)
  expect(await p.state()).toBe('locked') // still signed in: the phrase screen can follow
  await p.unlockWithPhrase(PHRASE, 'changed-elsewhere')
  expect(await p.staleKey()).toBe(false)
  expect(await p.state()).toBe('unlocked')
  expect(local.d.sealed).toBeDefined()
})

test('stale key through 2FA discards once the code is proven', async () => {
  const { e, local } = env()
  const p = new Pass(e)
  await setup(p)
  await p.lock()
  local.d.sealed = { ...local.d.sealed, b64: btoa('sealed:other') } // sealed under another password
  expect(await p.signIn('a@b.c', '2fa')).toBe('second_factor')
  expect(local.d.sealed).toBeDefined() // nothing is judged before the second factor
  await p.verifySecondFactor('123456')
  expect(local.d.sealed).toBeUndefined()
  expect(await p.staleKey()).toBe(true)
})

test('a typo on unlock never discards the sealed key', async () => {
  const { e, local } = env()
  const p = new Pass(e)
  await setup(p)
  await p.lock()
  const sealed = local.d.sealed
  await expect(p.unlock('bad')).rejects.toThrow('invalid_credentials')
  await expect(p.signIn('a@b.c', 'bad')).rejects.toThrow('invalid_credentials')
  expect(local.d.sealed).toEqual(sealed)
  expect(await p.staleKey()).toBe(false)
  expect(await p.needsPhrase()).toBe(false)
  await p.unlock('pw')
  expect(await p.state()).toBe('unlocked')
})

test('first unlock registers the device and writes the sealed session; every later sign-in (new token) registers again', async () => {
  const { e, local, calls } = env()
  const p = new Pass(e)
  await setup(p)
  expect(calls.registered).toBe(1)
  expect(local.d.device_id).toMatch(/^[0-9a-f-]{36}$/)
  expect(typeof local.d.revoke).toBe('string')
  expect(local.d.session).toBeInstanceOf(Uint8Array)
  await p.lock()
  await p.unlock('pw')
  expect(calls.registered).toBe(2)
})

test('sign-in after a 401 (new session token) calls register again', async () => {
  const { e, calls } = env()
  const p = new Pass(e)
  await setup(p)
  expect(calls.registered).toBe(1)
  await p.signIn('a@b.c', 'pw') // the old token was refused with 401; the app signs in again
  expect(calls.registered).toBe(2)
})

test('sign-out leaves no key in KV; a call that rejects is followed by the stored secret, once', async () => {
  const { e, local, calls } = env({ remoteRejects: true })
  const p = new Pass(e)
  await setup(p)
  await e.local.set({ autoLockMin: 5, 'recent:x': 1 })
  await p.signOut()
  expect(calls.signOutRemote).toBe(1)
  expect(calls.revokeWithSecret).toBe(1) // the session was held by another call
  expect(calls.broadcast).toBe(1)
  expect(Object.keys(local.d)).toEqual(['autoLockMin']) // settings only: no email, sealed, session, revoke, device_id, pin, snapshot, recent
  expect(await p.state()).toBe('signed-out')
})

test('sign-out while locked revokes with the stored secret, once, even when it rejects', async () => {
  const { e, local, calls } = env({ remoteRejects: true })
  const p = new Pass(e)
  await setup(p)
  await p.lock() // the session is gone from memory, the stored revoke secret is what is left
  await p.signOut()
  expect(calls.revokeWithSecret).toBe(1)
  expect(calls.signOutRemote).toBe(0)
  expect(Object.keys(local.d)).toEqual([])
})

test('forgetDevice also drops the settings', async () => {
  const { e, local } = env()
  const p = new Pass(e)
  await setup(p)
  await e.local.set({ autoLockMin: 5, theme: 'dark' })
  await p.forgetDevice()
  expect(Object.keys(local.d)).toEqual([])
})

test('pendingPassword dies on lock, sign-out and an ended 2FA flow', async () => {
  const pending = (p: Pass) => (p as any).core.pendingPassword as string | undefined
  for (const end of ['lock', 'signOut'] as const) {
    const p = new Pass(env().e)
    expect(await p.signIn('a@b.c', '2fa')).toBe('second_factor')
    expect(pending(p)).toBe('2fa')
    await p[end]()
    expect(pending(p)).toBeUndefined()
  }
  const p = new Pass(env().e)
  await p.signIn('a@b.c', '2fa')
  await expect(p.verifySecondFactor('000000')).rejects.toThrow() // a wrong code may be retried
  expect(pending(p)).toBe('2fa')
  await p.verifySecondFactor('123456')
  expect(pending(p)).toBeUndefined()
})

test('classify sorts the board error states', () => {
  expect(classify(new Error('invalid_credentials')).kind).toBe('wrong')
  expect(classify(new Error('whatever'), false).kind).toBe('offline')
  expect(classify(new Error('Failed to fetch')).kind).toBe('offline')
  expect(classify(new Error('429 rate_limited retry_after 45'))).toMatchObject({ kind: 'rate', wait: 45 })
  expect(classify(new Error('too many requests')).wait).toBe(30)
  expect(classify(new Error('account_locked')).kind).toBe('locked')
  expect(classify(new Error('account_deleted')).kind).toBe('deleted')
  expect(classify(new Error('boom')).kind).toBe('other')
})

test('parsePhrase takes plain and numbered lists', () => {
  expect(parsePhrase('harbor maple quiet')).toEqual(['harbor', 'maple', 'quiet'])
  expect(parsePhrase('1. harbor\n2) Maple\n3 quiet\n4:lantern')).toEqual(['harbor', 'maple', 'quiet', 'lantern'])
  expect(parsePhrase('  ')).toEqual([])
})

test('linkFinish and recoverFinish return a device-registration failure instead of throwing', async () => {
  const { e } = env()
  let unlocked = false
  const sess = (): any => ({
    linkFinish: async () => new TextEncoder().encode('sealed:pw'), unlockSealed: () => { unlocked = true },
    registerDevice: async () => { throw new Error('boom') }, sealSession: () => new Uint8Array([1]),
    isSignedIn: () => true, isUnlocked: () => unlocked, lock() {}, signOut() {}, listVaults: async () => [],
  })
  const p = new Pass({ ...e, makeSession: async () => sess(), account: { signUpStart: async () => ({}), recoverStart: async () => {}, recoverFinish: async () => { unlocked = true; return sess() } } } as any)
  await e.local.set({ email: 'a@b.c' })
  expect(await p.linkFinish('l', 'pw')).toContain('boom')
  const q = new Pass({ ...e, makeSession: async () => sess(), account: { recoverStart: async () => {}, recoverFinish: async () => sess() } } as any)
  await q.recoverStart('a@b.c', 'one two three')
  expect(await q.recoverFinish('newpw')).toContain('boom')
})

test('phraseFailure: only a words error is "wrong words"; a thrown runtime error is not', async () => {
  const { phraseFailure } = await import('../src/app/auth.ts')
  expect(phraseFailure(new Error('wrong_words'))).toBe('words')
  expect(phraseFailure(new Error('auth: wrong_words'))).toBe('words')
  expect(phraseFailure(new Error('That master key does not open this account.'))).toBe('words')
  expect(phraseFailure(new TypeError('WebAssembly.instantiate(): Wasm code generation disallowed by embedder'))).toBe('other')
  expect(phraseFailure(new Error('Beebeeb Pass is not responding'))).toBe('other')
  expect(phraseFailure(new Error('auth: server (403)'))).toBe('other')
  expect(phraseFailure(new Error('Failed to fetch'))).toBe('offline')
})

const stale = async () => { // a signed-in device whose sealed key the new password cannot open: the phrase step follows
  const { e, local } = env()
  const p = new Pass(e)
  await setup(p)
  await p.lock()
  await p.signIn('a@b.c', 'changed-elsewhere')
  return { p, local }
}

test('held sign-in password: the phrase step needs none, and the sealed key is made from it', async () => {
  const { p, local } = await stale()
  await p.unlockWithPhrase(PHRASE, '')
  expect(await p.state()).toBe('unlocked')
  expect(new TextDecoder().decode(Uint8Array.from(atob(local.d.sealed.b64), (c) => c.charCodeAt(0)))).toBe('sealed:changed-elsewhere')
})

test('held sign-in password: used once, then password_needed', async () => {
  const { p } = await stale()
  await p.unlockWithPhrase(PHRASE, '')
  await expect(p.unlockWithPhrase(PHRASE, '')).rejects.toThrow('password_needed')
})

test('held sign-in password: a wrong phrase keeps it for the next try', async () => {
  const { p } = await stale()
  await expect(p.unlockWithPhrase('wrong', '')).rejects.toThrow('bad phrase')
  await p.unlockWithPhrase(PHRASE, '')
  expect(await p.state()).toBe('unlocked')
})

test('held sign-in password: dropped by lock and by sign-out', async () => {
  const a = await stale()
  await a.p.lock()
  await expect(a.p.unlockWithPhrase(PHRASE, '')).rejects.toThrow() // not signed in
  const b = await stale()
  await b.p.signOut()
  await expect(b.p.unlockWithPhrase(PHRASE, '')).rejects.toThrow() // signed out
  await b.p.signIn('a@b.c', 'other') // a new sign-in holds its own password, not the old one
  await b.p.unlockWithPhrase(PHRASE, '')
  expect(await b.p.state()).toBe('unlocked')
})

test('held sign-in password: gone after 10 minutes', async () => {
  const { p } = await stale()
  const now = Date.now
  Date.now = () => now() + 10 * 60_000 + 1
  try { await expect(p.unlockWithPhrase(PHRASE, '')).rejects.toThrow('password_needed') } finally { Date.now = now }
})

test('held sign-in password: none when the sign-in opened the vault', async () => {
  const { e } = env()
  const p = new Pass(e)
  await setup(p)
  await p.lock()
  await p.signIn('a@b.c', 'pw') // sealed key opens
  await expect(p.unlockWithPhrase(PHRASE, '')).rejects.toThrow('password_needed')
})
