import { expect, test } from 'bun:test'
import { applyFilter, expiryState, listSections, matchesQuery, railLetters, typeCounts, typeWord } from '../src/list.ts'
import type { Item, ItemRow } from '../src/pass.ts'
import { offsetsOf, visibleRange } from '../src/app/vlist.ts'

const NOW = Date.UTC(2026, 10, 18)
const DAY = 86_400_000
let n = 0
const row = (title: string, o: Partial<Item> = {}): ItemRow => ({ id: 'i' + ++n, revision: 1, item: { type: 'login', title, urls: [], notes: '',
  created: 1, updated: 1, fields: [], ...o } })
const ids = (rs: ItemRow[]) => rs.map((r) => r.item.title)

const rows = [
  row('Zeta', { favorite: true }),
  row('alpha', { pinned: true, urls: ['https://alpha.example'], tags: ['Work'],
    fields: [{ id: 'u', name: 'Username', kind: 'text', value: 'ann@x.io' }, { id: 'p', name: 'Password', kind: 'hidden', value: 'hunter2' }] }),
  row('Bank', { type: 'card', fields: [{ id: 'n', name: 'Number', kind: 'text', value: '1' }] }),
  row('Old', { archived: 5 }),
  row('Gone', { trashed: NOW - 40 * DAY }),
  row('Recent bin', { trashed: NOW - 2 * DAY, favorite: true }),
  row('Mid', { pinned: true }),
]

test('All excludes trash and archive; their views show only their own', () => {
  expect(ids(applyFilter(rows, {}))).toEqual(['alpha', 'Mid', 'Bank', 'Zeta'])
  expect(ids(applyFilter(rows, { archived: true }))).toEqual(['Old'])
  expect(ids(applyFilter(rows, { trash: true }))).toEqual(['Gone', 'Recent bin'])
  expect(ids(applyFilter(rows, { favorites: true }))).toEqual(['Zeta'])
})
test('pinned first, then by title, case-insensitive', () => {
  expect(ids(applyFilter(rows, {})).slice(0, 2)).toEqual(['alpha', 'Mid'])
  const s = listSections(applyFilter(rows, {}))
  expect(ids(s.pinned)).toEqual(['alpha', 'Mid'])
  expect(railLetters(s.letters)).toEqual(['B', 'Z'])
})
test('filter matrix: type, tag, favourites, combined', () => {
  expect(ids(applyFilter(rows, { type: 'card' }))).toEqual(['Bank'])
  expect(ids(applyFilter(rows, { tag: 'work' }))).toEqual(['alpha'])
  expect(ids(applyFilter(rows, { type: 'login', favorites: true }))).toEqual(['Zeta'])
  expect(ids(applyFilter(rows, { type: 'card', favorites: true }))).toEqual([])
  expect(ids(applyFilter(rows, { trash: true, favorites: true }))).toEqual(['Recent bin'])
  const v = (r: ItemRow) => (r.item.title === 'Bank' ? 'v2' : 'v1')
  expect(ids(applyFilter(rows, { vaultId: 'v2' }, v))).toEqual(['Bank'])
})
test('search covers title, username, urls, field names, tags; not hidden values', () => {
  const a = rows[1]!.item
  for (const q of ['ALP', 'ann@', 'alpha.example', 'passw', 'wor']) expect(matchesQuery(a, q)).toBe(true)
  expect(matchesQuery(a, 'hunter2')).toBe(false)
  expect(matchesQuery(a, '  ')).toBe(true)
  expect(ids(applyFilter(rows, { q: 'number' }))).toEqual(['Bank'])
  expect(ids(applyFilter(rows, { q: 'old' }))).toEqual([])
  expect(ids(applyFilter(rows, { q: 'old', archived: true }))).toEqual(['Old'])
})
test('search order: tier first, titles A-Z inside, pinned not first, same as the popup', async () => {
  const { rankedForSearch } = await import('../src/app/itemlist.ts')
  const mk = (title: string, extra: Partial<Item> = {}) => row(title, extra)
  const rs = [mk('Zed', { urls: ['https://google.example'], pinned: true }), mk('Notes', { notes: 'google here' } as Partial<Item>), mk('Beta', { urls: ['https://x.example/google'] }), mk('Google Docs')]
  expect(rankedForSearch(rs, 'google').map((r) => r.item.title)).toEqual(['Google Docs', 'Zed', 'Beta', 'Notes'])
})
test('typeCounts ignore the type filter itself', () => {
  expect(typeCounts(rows, { type: 'card' })).toEqual([['login', 3], ['card', 1]])
})
test('expiry rule: card and ID within 60 days or past', () => {
  const c = (expires: string, type: Item['type'] = 'card') => expiryState(row('x', { type, expires }).item, NOW)
  expect(c('2026-10')).toBe('expired')
  expect(c('2026-11')).toBe('soon') // valid to the end of November
  expect(c('2027-01')).toBeUndefined() // ends 1 Feb, 75 days out
  expect(c('2027-01-16')).toBe('soon') // ends 17 Jan 00:00 = exactly 60 days
  expect(c('2027-01-17')).toBeUndefined()
  expect(c('2026-11-17')).toBe('expired')
  expect(c('2026-11-18')).toBe('soon')
  expect(c('2026-12-31', 'passport')).toBe('soon')
  expect(c('2026-01', 'login')).toBeUndefined()
  expect(c('nonsense')).toBeUndefined()
  expect(expiryState(row('x', { type: 'card' }).item, NOW)).toBeUndefined()
})
test('windowed list: offsets are prefix sums and the visible range is the rows that touch the viewport plus overscan', () => {
  const o = offsetsOf([32, 46, 46, 50, 32, 46]) // header, 3 rows, header, row
  expect(o).toEqual([0, 32, 78, 124, 174, 206, 252])
  expect(visibleRange(o, 0, 100, 0)).toEqual([0, 3]) // rows 0..2 touch 0..100
  expect(visibleRange(o, 80, 130, 0)).toEqual([2, 4])
  expect(visibleRange(o, 80, 130, 1)).toEqual([1, 5])
  expect(visibleRange(o, 5000, 5600, 2)).toEqual([3, 6]) // scrolled past the end: the last row and its overscan
  expect(visibleRange(o, 0, 100, 99)).toEqual([0, 6])
  expect(visibleRange(offsetsOf([]), 0, 100, 3)).toEqual([0, 0])
  const big = offsetsOf(Array.from({ length: 1300 }, () => 46))
  const [a, b] = visibleRange(big, 46 * 600, 46 * 600 + 560, 8)
  expect(b - a).toBeLessThan(30) // 1300 rows, about 20 drawn
})
test('filtering with a query is case-insensitive over cached text and keeps title order', () => {
  const rs = [row('beta site'), row('Alpha'), row('alphabet soup', { urls: ['https://beta.example'] })]
  expect(ids(applyFilter(rs, { q: 'BETA' }))).toEqual(['alphabet soup', 'beta site'])
  expect(ids(applyFilter(rs, { q: 'beta' }))).toEqual(['alphabet soup', 'beta site'])
})

test('typeWord: the kind of an item inside a sentence', () => {
  expect(['login', 'ssh', 'wifi', 'api_credential', 'driver_licence', 'custom'].map((k) => typeWord(k as Item['type'])))
    .toEqual(['login', 'server', 'Wi-Fi network', 'API credential', 'driver licence', 'custom item'])
})
