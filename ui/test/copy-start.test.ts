import { expect, test, jest } from 'bun:test'
import { attachSnapshot, copySoon, flushCopy, COPY_QUIET_MS } from '../src/pass/snapshot.ts'

// A session the way the wasm object looks: one cached pull (pullRows), a snapshot export/load, and the list.
function fake(opts: { online?: boolean; rows?: any[]; list?: () => Promise<any> } = {}) {
  const kv: Record<string, any> = {}
  const order: string[] = []
  let writes = 0
  const loaded: Uint8Array[] = []
  let saves = 0
  const s: any = {
    isUnlocked: () => true,
    isOnline: () => opts.online ?? true,
    listVaults: opts.list ?? (async () => { order.push('listVaults'); return [{ id: 'v' }] }),
    pullRows: async (_v: string, since: number) => {
      order.push('pullRows')
      return { revision: 5, items: opts.rows ?? [{ id: 'i1', revision: 5, deleted: false, item: { title: 'T', type: 'login' } }], since }
    },
    saveItem: async () => { saves++; return 2 },
    deleteItem: async () => 3,
    travelSet: async () => {},
    snapshotExport: () => new TextEncoder().encode(JSON.stringify({ v: 1, last_synced: 0, vaults: [], marked: true })),
    snapshotLoad: (b: Uint8Array) => { order.push('snapshotLoad'); loaded.push(b) },
  }
  const core: any = {
    session: s, leaving: false, missed: 0,
    env: { local: {
      get: async (keys: string[]) => Object.fromEntries(keys.filter((k) => k in kv).map((k) => [k, kv[k]])),
      set: async (o: any) => { writes++; for (const [k, v] of Object.entries(o)) kv[k] = v },
      remove: async (keys: string[]) => { for (const k of keys) delete kv[k] },
    } },
  }
  return { core, s, kv, order, writes: () => writes, loaded: () => loaded, saves: () => saves }
}

const markedCopy = (vaults: { id: string; revision: number }[]) =>
  new TextEncoder().encode(JSON.stringify({ v: 1, last_synced: 0, marked: true, vaults: vaults.map((v) => ({ row: { id: v.id }, revision: v.revision, items: [] })) }))

test('a marked copy is loaded before the first list and the first pullRows follows', async () => {
  const t = fake()
  t.kv.snapshot = markedCopy([{ id: 'v', revision: 5 }])
  attachSnapshot(t.core, t.s)
  await t.s.listVaults()
  expect(t.order).toEqual(['snapshotLoad', 'listVaults']) // the crate knows the rows before the server is asked
  expect(t.loaded().length).toBe(1)
  const r = await t.s.pullRows('v', 0)
  expect(r.items.length).toBe(1)
  expect(t.order).toEqual(['snapshotLoad', 'listVaults', 'pullRows'])
  await flushCopy(t.core)
  expect(t.kv.snapshot).toBeDefined() // the server answered: a copy is written again after the pull
})

test('an unmarked copy is not loaded before the first list', async () => {
  const t = fake()
  t.kv.snapshot = new TextEncoder().encode(JSON.stringify({ v: 1, last_synced: 0, vaults: [{ row: { id: 'v' }, revision: 5, items: [] }] }))
  attachSnapshot(t.core, t.s)
  await t.s.listVaults()
  expect(t.loaded().length).toBe(0)
  expect(t.order).toEqual(['listVaults'])
})

test('travel mode on removes the copy and no timer writes it back', async () => {
  const t = fake()
  attachSnapshot(t.core, t.s)
  await t.s.listVaults()
  await t.s.pullRows('v', 0)
  await flushCopy(t.core)
  expect(t.kv.snapshot).toBeDefined()
  await t.s.travelSet(true)
  expect('snapshot' in t.kv).toBe(false)
  await t.s.saveItem('v', 'i1', {}, 1)
  await flushCopy(t.core)
  expect('snapshot' in t.kv).toBe(false)
})

test('two saves within 2 seconds write one copy', async () => {
  jest.useFakeTimers()
  try {
    const t = fake()
    attachSnapshot(t.core, t.s)
    await t.s.listVaults()
    await t.s.pullRows('v', 0) // schedules the first copy
    jest.advanceTimersByTime(COPY_QUIET_MS)
    await t.s.listVaults() // its turn in the queue waits for the queued write
    expect(t.writes()).toBe(1)
    const before = t.writes()
    await t.s.saveItem('v', 'i1', {}, 1)
    await t.s.saveItem('v', 'i1', {}, 2)
    expect(t.writes()).toBe(before) // quiet first, and one timer for both saves
    jest.advanceTimersByTime(COPY_QUIET_MS)
    await t.s.listVaults()
    expect(t.writes()).toBe(before + 1)
  } finally { jest.useRealTimers() }
})

test('nothing is written once core.leaving is true', async () => {
  const t = fake()
  attachSnapshot(t.core, t.s)
  await t.s.listVaults()
  t.core.leaving = true
  await t.s.pullRows('v', 0)
  await t.s.saveItem('v', 'i1', {}, 1)
  await flushCopy(t.core)
  expect(t.writes()).toBe(0)
  copySoon(t.core, t.s)
  await flushCopy(t.core)
  expect(t.writes()).toBe(0)
})

test('a list that did not come from the server refuses a save with offline_read_only', async () => {
  // The list met no answer (it counts as missed), so it did not come from the server.
  let core!: any
  const t = fake({ online: false, list: async () => { core.missed++; return [{ id: 'v' }] } })
  core = t.core
  t.kv.snapshot = markedCopy([{ id: 'v', revision: 5 }])
  attachSnapshot(t.core, t.s)
  await t.s.listVaults()
  expect(t.loaded().length).toBe(1) // the marked copy went in before the list
  await expect(t.s.saveItem('v', 'i1', {}, 1)).rejects.toThrow('offline_read_only')
  expect(t.saves()).toBe(0)
})
