import { expect, test } from 'bun:test'
import { Pass } from '../src/pass.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'

const kv = (): KV => {
  const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}

// Mimics wasm-bindgen: an async `&mut self` call (recordUse, listVaults) rejects any other call while it runs.
test('a record-use racing a pull or vault list is never dropped and never re-enters the wasm object', async () => {
  let busy = false, recorded = 0, clashes = 0
  const guard = <T>(ms: number, v: T) => async (): Promise<T> => {
    if (busy) { clashes++; throw new Error('recursive use of an object detected which would lead to unsafe aliasing in rust') }
    busy = true
    await new Promise((r) => setTimeout(r, ms))
    busy = false
    return v
  }
  const s = {
    signIn: async () => 'signed_in', unlockWithRecoveryPhrase: async () => {}, isSignedIn: () => true, isUnlocked: () => true,
    lock: () => {}, signOut: () => {}, free: () => {}, signOutRemote: async () => {},
    listVaults: guard(5, [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }]),
    pullItems: guard(5, { revision: 1, items: [] }),
    recordUse: async () => { await guard(5, 0)(); recorded++ },
  } as unknown as SessionLike
  const e: Env = {
    local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => s,
    scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array(1),
  }
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw'); await p.unlockWithPhrase('x', 'pw')
  const ops: Promise<unknown>[] = []
  for (let i = 0; i < 5; i++) { ops.push(p.recordUse('v', 'i', 'x.com', 1000 + i)); ops.push(p.items('v')); ops.push(p.vaults()) }
  await Promise.all(ops)
  expect(clashes).toBe(0)
  expect(recorded).toBe(5)
})
