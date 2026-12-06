import { expect, test } from 'bun:test'
import { readFileSync, readdirSync } from 'node:fs'
import { Pass } from '../src/pass.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'

const dir = new URL('../src/pass/', import.meta.url)
const types = readFileSync(new URL('types.ts', dir), 'utf8')
const snap = readFileSync(new URL('snapshot.ts', dir), 'utf8')

// Every async method on the wasm session type must be queued by the one wrapper (snapshot.ts) or be a listed sign-in/unlock call.
test('every async SessionLike method goes through the one session queue', () => {
  const body = types.slice(types.indexOf('export interface SessionLike'))
  const block = body.slice(0, body.search(/\n}\n/))
  const asyncNames = [...block.matchAll(/^\s+([A-Za-z]+)\??\(.*Promise</gm)].map((m) => m[1]!)
  expect(asyncNames.length).toBeGreaterThan(40)
  const listed = (name: string) => new RegExp(`['"]${name}['"]`).test(snap)
  expect(asyncNames.filter((n) => !listed(n))).toEqual([])
  const un = /UNQUEUED_ASYNC = \[([^\]]*)\]/s.exec(snap)![1]!
  for (const n of asyncNames) if (un.includes(`'${n}'`)) expect(snap.slice(0, snap.indexOf('UNQUEUED_ASYNC'))).not.toMatch(new RegExp(`wrap\\('${n}'`))
})

test('no second queue next to the session wrapper', () => {
  for (const f of readdirSync(dir)) {
    if (!f.endsWith('.ts') || f === 'queue.ts') continue
    const src = readFileSync(new URL(f, dir), 'utf8')
    expect(src.match(/createQueue\(/g)?.length ?? 0).toBe(f === 'snapshot.ts' ? 1 : 0)
    expect(src).not.toMatch(/let tail\b/)
  }
})

const kv = (): KV => {
  const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}

// wasm-bindgen: an async call holds the object; any other call meanwhile throws.
test('a live event (pullChanged, syncVault) + copy (recordUse) + pull never re-enter the wasm object', async () => {
  let busy = false, clashes = 0, recorded = 0
  const guard = <T>(v: T, ms = 4) => async (): Promise<T> => {
    if (busy) { clashes++; throw new Error('recursive use of an object detected which would lead to unsafe aliasing in rust') }
    busy = true; await new Promise((r) => setTimeout(r, ms)); busy = false
    return v
  }
  const s = {
    signIn: async () => 'signed_in', unlockWithRecoveryPhrase: async () => {}, isSignedIn: () => true, isUnlocked: () => true,
    lock: () => {}, signOut: () => {}, free: () => {}, signOutRemote: async () => {},
    listVaults: guard([{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }]),
    pullItems: guard({ revision: 1, items: [] }), pullChanged: guard({ revision: 1, items: [] }), syncVault: guard({ revision: 1, items: [] }),
    recordUse: async () => { await guard(0)(); recorded++ }, lastUsed: guard({}),
  } as unknown as SessionLike
  const e: Env = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => s,
    scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array(1) }
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw'); await p.unlockWithPhrase('x', 'pw')
  const ops: Promise<unknown>[] = []
  for (let i = 0; i < 5; i++) {
    ops.push((s as any).pullChanged('v'), (s as any).syncVault('v'), p.recordUse('v', 'i', 'x.com', 1000 + i), p.items('v'), p.lastUsed('v'))
  }
  await Promise.all(ops)
  expect(clashes).toBe(0)
  expect(recorded).toBe(5)
})
