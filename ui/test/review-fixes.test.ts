import { expect, test } from 'bun:test'
import { refreshVaults } from '../src/app/shell.ts'
import { attachSnapshot, flushCopy, writeSnapshot } from '../src/pass/snapshot.ts'

// 1: edit an item, then snapshot: the mirror (cache) holds the edit.
test('an edit made this session is in the next snapshot', async () => {
  const cache = new Map<string, string>()
  const server = new Map<string, string>([['a', 'old']])
  const s: any = {
    isUnlocked: () => true,
    isOnline: () => true,
    listVaults: async () => [],
    pullItems: async (_v: string, since: number) => ({ revision: 1, items: [...server].map(([id, item]) => ({ id, revision: 1, deleted: false, item })), since }),
    cacheFetched: (_v: string, j: string) => { cache.clear(); for (const r of JSON.parse(j).items) cache.set(r.id, r.item) },
    forgetCached: (_v: string, id: string) => void cache.delete(id),
    syncVault: async () => { for (const [id, item] of server) cache.set(id, item); return { revision: 2 } },
    saveItem: async (_v: string, id: string, item: string) => { server.set(id, item); return 2 },
    snapshotExport: () => new TextEncoder().encode(JSON.stringify([...cache])),
  }
  const stored: Record<string, any> = {}
  const core: any = { session: s, env: { local: { set: async (o: any) => void Object.assign(stored, o), remove: async () => {} } } }
  attachSnapshot(core, s)
  await s.pullItems('v', 0)
  await s.saveItem('v', 'a', 'new', 1)
  await flushCopy(core)
  expect(JSON.parse(new TextDecoder().decode(stored.snapshot))).toEqual([['a', 'new']])
  await s.pullItems('v', 1) // a delta pull keeps the mirror current too
  server.set('b', 'x')
  await s.pullItems('v', 2)
  await flushCopy(core)
  expect(JSON.parse(new TextDecoder().decode(stored.snapshot))).toEqual([['a', 'new'], ['b', 'x']])
  void writeSnapshot
})

// 3: a removed vault leaves the sidebar list, and the open vault falls back to the first.
test('a removed vault leaves the vault list', async () => {
  const ctx: any = { vaults: [{ id: 'a' }, { id: 'b' }], vault: { id: 'b' }, sel: 'x', filter: { q: 'y' }, pass: { vaults: async () => [{ id: 'a' }] } }
  expect(await refreshVaults(ctx)).toBe(true)
  expect(ctx.vaults.map((v: any) => v.id)).toEqual(['a'])
  expect(ctx.vault.id).toBe('a')
  expect(ctx.sel).toBeUndefined()
  ctx.pass.vaults = async () => [{ id: 'a' }, { id: 'c' }] // a new vault: the open one stays
  expect(await refreshVaults(ctx)).toBe(false)
  expect(ctx.vaults.length).toBe(2)
})
