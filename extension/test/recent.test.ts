import { expect, test } from 'bun:test'
import { recentRows } from '../../ui/src/list.ts'
import type { Item, ItemRow } from '../../ui/src/pass.ts'

const row = (id: string, created: number, updated: number): ItemRow =>
  ({ id, revision: 1, item: { v: 2, type: 'login', title: id, fields: [], urls: [], notes: '', created, updated, tags: [], favorite: false, sections: [] } as unknown as Item })

test('Recent orders by the last of used, created or changed, newest first', () => {
  const rows = [row('old', 100, 100), row('used', 100, 100), row('added', 5000, 5000), row('edited', 100, 4000)]
  const ids = recentRows(rows, { used: { 'x.io': 3000 } }, 10).map((r) => r.id)
  expect(ids).toEqual(['added', 'edited', 'used', 'old'])
})
test('a use newer than the edit wins; max cuts the list', () => {
  const rows = [row('a', 1, 2000), row('b', 1, 1000)]
  expect(recentRows(rows, { b: { k: 9000 } }).map((r) => r.id)).toEqual(['b', 'a'])
  expect(recentRows(rows, {}, 1).map((r) => r.id)).toEqual(['a'])
})
test('rows with no time at all are dropped', () => {
  expect(recentRows([row('z', 0, 0)], {})).toEqual([])
})
