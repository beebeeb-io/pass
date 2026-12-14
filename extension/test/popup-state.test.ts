import { expect, test } from 'bun:test'
import { clearView, loadView, saveView, VIEW_KEY } from '../src/popup-state.ts'

const g = globalThis as any
const mem: Record<string, unknown> = {}
g.chrome = { storage: { session: {
  get: async (k: string) => (k in mem ? { [k]: mem[k] } : {}),
  set: async (o: Record<string, unknown>) => void Object.assign(mem, o),
  remove: async (k: string) => void delete mem[k],
} } }

test('a saved view comes back for the same account only', async () => {
  await saveView({ account: 'a@b.c', screen: 'item', vaultId: 'v1', itemId: 'i1', type: 'login', q: 'git', scroll: 120, at: 1 })
  expect(await loadView('a@b.c')).toMatchObject({ screen: 'item', itemId: 'i1', q: 'git', scroll: 120 })
  expect(await loadView('other@b.c')).toBeUndefined()
  expect(await loadView('')).toBeUndefined()
})

test('a junk value is ignored; clearView forgets', async () => {
  mem[VIEW_KEY] = { account: 'a@b.c', screen: 'nope', at: 1 }
  expect(await loadView('a@b.c')).toBeUndefined()
  await saveView({ account: 'a@b.c', screen: 'list', at: 2 })
  await clearView()
  expect(await loadView('a@b.c')).toBeUndefined()
})

test('no session storage: nothing throws', async () => {
  const saved = g.chrome
  g.chrome = {}
  await saveView({ account: 'a@b.c', screen: 'list', at: 3 })
  expect(await loadView('a@b.c')).toBeUndefined()
  await clearView()
  g.chrome = saved
})
