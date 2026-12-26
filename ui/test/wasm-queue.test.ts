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

// The pin store's calls are not async: beside a running call wasm throws at them, so they wait their turn on the same queue.
test('the people list, a compare and the contacts never touch the pin store while another call runs', async () => {
  let busy = false, clashes = 0, loads = 0
  const clash = () => { if (busy) { clashes++; throw new Error('recursive use of an object detected which would lead to unsafe aliasing in rust') } }
  const slow = <T>(v: T) => async (): Promise<T> => { clash(); busy = true; await new Promise((r) => setTimeout(r, 3)); busy = false; return v }
  const now = <T>(v: T, also?: () => void) => (): T => { clash(); also?.(); return v }
  const s = {
    signIn: async () => 'signed_in', unlockWithRecoveryPhrase: slow(undefined), isSignedIn: () => true, isUnlocked: () => true,
    lock: () => {}, signOut: () => {}, free: () => {}, signOutRemote: async () => {},
    listVaults: slow([{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }]), pullItems: slow({ revision: 1, items: [] }), syncVault: slow({ revision: 1, items: [] }),
    ownUserId: slow('me'), members: slow([{ user_id: 'u2', role: 'editor' }]), invites: slow([]), sharedItems: slow([]), myItemShares: slow([]), peerRepin: slow(undefined), emergencyList: slow([]),
    peersClear: now(undefined, () => { loads++ }), peersLoad: now(undefined), peersBlob: now('b'), peersDirty: now(true), peersSaved: now(undefined),
    peersList: now([{ email: 'bob@x.nl', user_id: 'u2', key_fp: 'f', compared: false }]), lookupEmail: now('u2'), peerMarkCompared: now(true),
  } as unknown as SessionLike
  const e: Env = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => s,
    scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array(1) }
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw'); await p.unlockWithPhrase('x', 'pw')
  const ops: Promise<unknown>[] = []
  for (let i = 0; i < 4; i++) ops.push(p.items('v'), p.members('v'), p.invites(true), p.sharedItems(true), p.markCompared('u2', 'f'), p.knowsEmail('bob@x.nl'), p.emergencyList(true))
  await Promise.all(ops)
  expect(clashes).toBe(0)
  expect(loads).toBe(1)
  expect((await p.members('v'))[0]!.email).toBe('bob@x.nl')
})
