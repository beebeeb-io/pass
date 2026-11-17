import { expect, test } from 'bun:test'
import { filterItems, groupByLetter, Locked, Pass } from '../src/pass.ts'
import type { Env, Item, KV, SessionLike } from '../src/pass.ts'

const kv = (): KV & { d: Record<string, any> } => {
  const d: Record<string, any> = {}
  return { d, get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
const item = (title: string, type: Item['type'] = 'login'): Item =>
  ({ type, title, fields: [{ id: '1', name: 'Username', kind: 'text', value: 'a@b.c' }], urls: ['https://x.io'], notes: '', created: 1, updated: 2 })

function env() {
  const local = kv(), session = kv()
  const clip: string[] = []
  const fake: SessionLike = {
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'Personal', icon: '' }],
    pullItems: async () => ({ revision: 1, items: [
      { id: 'a', revision: 1, deleted: false, item: item('Zed') }, { id: 'b', revision: 1, deleted: true, item: null },
      { id: 'c', revision: 1, deleted: false, item: item('apple') }] }),
    saveItem: async () => 1, deleteItem: async () => 1,
  }
  const e: Env = {
    local, session, fetch: (async () => new Response('{}')) as any,
    auth: { signIn: async () => ({ userId: 'u', sessionToken: 't', masterKey: new Uint8Array(32).fill(7) }) },
    makeSession: async () => fake, scheduleLock() {}, cancelLock() {}, writeClipboard: async (t) => void clip.push(t),
  }
  return { e, local, session, clip }
}

test('sign in → unlocked; lock → locked; unlock again', async () => {
  const { e, session } = env()
  const p = new Pass(e)
  expect(await p.state()).toBe('signed-out')
  await p.signIn('a@b.c', 'pw')
  expect(await p.state()).toBe('unlocked')
  expect((await p.vaults())[0]!.name).toBe('Personal')
  await p.lock()
  expect(session.d.mk).toBeUndefined()
  expect(await p.state()).toBe('locked')
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
  await p.unlock('pw')
  expect(await p.state()).toBe('unlocked')
})

test('master key is never written to persistent storage', async () => {
  const { e, local } = env()
  await new Pass(e).signIn('a@b.c', 'pw')
  expect(JSON.stringify(local.d)).not.toContain('BwcH') // base64 of 0x07 bytes
  expect(Object.keys(local.d).sort()).toEqual(['email', 'token', 'userId'])
})

test('state restores from session storage after the popup reopens', async () => {
  const { e } = env()
  await new Pass(e).signIn('a@b.c', 'pw')
  expect(await new Pass(e).state()).toBe('unlocked')
})

test('items skips deleted; filter, sort and group', async () => {
  const { e, clip } = env()
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw')
  const rows = await p.items('v')
  expect(rows.length).toBe(2)
  expect(filterItems(rows, 'all', '').map((r) => r.item.title)).toEqual(['apple', 'Zed'])
  expect(filterItems(rows, 'note', '')).toEqual([])
  expect(filterItems(rows, 'all', 'ZED').length).toBe(1)
  expect(groupByLetter(filterItems(rows, 'all', '')).map(([l]) => l)).toEqual(['A', 'Z'])
  await p.copy('secret')
  expect(clip).toEqual(['secret'])
})
