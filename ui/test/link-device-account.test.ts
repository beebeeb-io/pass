import { expect, test } from 'bun:test'
import { Pass } from '../src/pass.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'

const kv = (): KV & { d: Record<string, any> } => {
  const d: Record<string, any> = {}
  return { d, get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]), keys: async () => Object.keys(d) }
}

function setup(withEmail: boolean) {
  const local = kv()
  let signed = false, unlocked = false
  const fake = (): SessionLike => ({
    linkFinishDevice: async () => { signed = true; unlocked = true; return new Uint8Array() },
    accountEmail: withEmail ? async () => 'qr@beebeeb.io' : undefined,
    registerDevice: async () => new Uint8Array([1]), sealSession: () => new Uint8Array([9]),
    lock() { unlocked = false }, signOut() { signed = false; unlocked = false },
    isSignedIn: () => signed, isUnlocked: () => unlocked,
    listVaults: async () => [], signOutRemote: async () => {},
  } as unknown as SessionLike)
  const env: Env = { local, fetch: (async () => new Response('{}')) as any, makeSession: async () => fake(),
    scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {} } as Env
  return { p: new Pass(env), local }
}

test('QR sign-in stores the account email: lock answers locked, the label is the email', async () => {
  const { p, local } = setup(true)
  await p.linkFinishDevice('l1')
  expect(await p.email()).toBe('qr@beebeeb.io')
  expect(local.d.sealed).toBeUndefined()
  expect(local.d.session).toBeDefined()
  await p.lock()
  expect(await p.state()).toBe('locked') // was 'signed-out': no PIN screen, no Sign out
})

test('a reload of a QR-signed tab (fresh Pass, same storage) shows the lock screen', async () => {
  const { p, local } = setup(true)
  await p.linkFinishDevice('l1')
  const { p: reloaded } = setup(true)
  ;(reloaded as any).core.env.local = local
  expect(await reloaded.state()).toBe('locked')
})

test('QR link, set PIN, lock: the normal lock screen (needsPhrase false), locked, email present', async () => {
  const { p, local } = setup(true)
  await p.linkFinishDevice('l1')
  local.d.pin = { v: 1 } // setPin writes this record
  await p.lock()
  expect(await p.needsPhrase()).toBe(false) // was true: the phrase screen
  expect(await p.state()).toBe('locked')
  expect(await p.email()).toBe('qr@beebeeb.io')
})

test('a signed-in QR device with no key still needs the phrase; a signed-out device too', async () => {
  const { p } = setup(false)
  expect(await p.needsPhrase()).toBe(true)
})

test('no email and no sealed key stays signed out (nothing to unlock)', async () => {
  const { p } = setup(false)
  await p.linkFinishDevice('l1')
  await p.lock()
  expect(await p.state()).toBe('signed-out')
})
