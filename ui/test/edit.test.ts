import { expect, test } from 'bun:test'
import { blankItem, CONFLICT_MSG, hasUrl, mapConflict, prepareItem, withUrl } from '../src/edit.ts'
import { Pass } from '../src/pass.ts'
import type { Env, Item, KV, SessionLike } from '../src/pass.ts'

const it = (o: Partial<Item> = {}): Item => ({ type: 'login', title: 'Ex', urls: ['https://example.com'], notes: '', created: 1, updated: 1,
  fields: [{ id: 'u', name: 'Username', kind: 'text', value: 'me' }, { id: 'p', name: 'Password', kind: 'hidden', value: 'pw' }], ...o })

test('templates per type', () => {
  expect(blankItem('login').fields.map((f) => f.name)).toEqual(['Username', 'Password'])
  expect(blankItem('note').fields).toEqual([])
  expect(blankItem('card').fields.map((f) => f.name)).toContain('Number')
  expect(blankItem('identity').fields.map((f) => f.name)).toContain('Email')
  expect(new Set(blankItem('card').fields.map((f) => f.id)).size).toBe(5)
})
test('prepareItem trims, drops empty rows and duplicate urls, keeps totp', () => {
  const out = prepareItem(it({ title: '  Ex ', urls: [' https://a.io ', '', 'https://a.io'], totp: ' JBSWY3DP ',
    fields: [...it().fields, { id: 'x', name: '', kind: 'text', value: '' }] }), 9)
  expect(out.title).toBe('Ex')
  expect(out.urls).toEqual(['https://a.io'])
  expect(out.fields.length).toBe(2)
  expect(out.totp).toBe('JBSWY3DP')
  expect(out.updated).toBe(9)
  expect(prepareItem(it({ type: 'note', totp: 'AAAA' })).totp).toBe('AAAA')
})
test('prepareItem refuses an empty title or a value without a name', () => {
  expect(() => prepareItem(it({ title: ' ' }))).toThrow('title')
  expect(() => prepareItem(it({ fields: [{ id: 'x', name: ' ', kind: 'text', value: 'v' }] }))).toThrow('name')
})
test('withUrl adds a site once', () => {
  const a = it()
  expect(withUrl(a, 'https://other.org', 5).urls).toEqual(['https://example.com', 'https://other.org'])
  expect(withUrl(a, 'example.com/')).toBe(a)
  expect(hasUrl(a, 'HTTPS://Example.com')).toBe(true)
})
test('conflict errors become one message', () => {
  expect(mapConflict(new Error('conflict:7')).message).toBe(CONFLICT_MSG)
  expect(mapConflict(new Error('boom')).message).toBe('boom')
})

const kv = (): KV => { const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) } }
function setup(opts: { conflict?: boolean } = {}) {
  const calls: any[] = []
  const sess: SessionLike = {
    createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
    signIn: async () => 'signed_in', verifySecondFactor: async () => {}, lock() {}, signOut() {},
    isSignedIn: () => true, isUnlocked: () => true, async unlockWithRecoveryPhrase() {}, unlockSealed() {},
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }],
    pullItems: async () => ({ revision: 1, items: [{ id: 'a', revision: 3, deleted: false, item: it() }, { id: 'n', revision: 1, deleted: false, item: it({ type: 'note', title: 'N', urls: [] }) }] }),
    saveItem: async (v, id, item, base) => { if (opts.conflict) throw new Error('conflict:9'); calls.push({ op: 'save', v, id, item, base }); return base + 1 },
    deleteItem: async (v, id, base) => { if (opts.conflict) throw new Error('conflict:9'); calls.push({ op: 'del', v, id, base }); return base + 1 },
  }
  const e: Env = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => sess, scheduleLock() {}, cancelLock() {},
    writeClipboard: async () => {}, totpState: async (s) => { if (s.toLowerCase() === 'bad') throw new Error('x'); return { code: '1', remaining: 1, period: 30, digits: 6 } } }
  return { p: new Pass(e), calls }
}

test('edit pushes at the revision read; create uses base 0; delete passes the revision', async () => {
  const { p, calls } = setup()
  await p.signIn('e', 'pw')
  await p.saveItem('v', 'a', it({ title: 'Renamed' }), 3)
  expect(calls[0]).toMatchObject({ op: 'save', id: 'a', base: 3 })
  expect(calls[0].item.title).toBe('Renamed')
  const id = await p.createItem('v', it({ title: 'New' }))
  expect(calls[1]).toMatchObject({ op: 'save', id, base: 0 })
  await p.deleteItem('v', 'a', 4)
  expect(calls[2]).toEqual({ op: 'del', v: 'v', id: 'a', base: 4 })
})
test('a stale save or delete reports the conflict; a bad totp secret is refused before pushing', async () => {
  const c = setup({ conflict: true })
  await c.p.signIn('e', 'pw')
  await expect(c.p.saveItem('v', 'a', it(), 1)).rejects.toThrow(CONFLICT_MSG)
  await expect(c.p.deleteItem('v', 'a', 1)).rejects.toThrow(CONFLICT_MSG)
  await expect(c.p.addSiteTo('https://new.io/x', 'v', 'a')).rejects.toThrow(CONFLICT_MSG)
  const { p, calls } = setup()
  await p.signIn('e', 'pw')
  await expect(p.saveItem('v', 'a', it({ totp: 'bad' }), 3)).rejects.toThrow('not valid')
  expect(calls.length).toBe(0)
})
test('search all lists every login; addSiteTo adds the origin at the row revision', async () => {
  const { p, calls } = setup()
  await p.signIn('e', 'pw')
  expect((await p.allLogins()).map((m) => m.row.id)).toEqual(['a'])
  expect((await p.matches('https://new.io/')).length).toBe(0)
  await p.addSiteTo('https://new.io/login?x=1', 'v', 'a')
  expect(calls[0]).toMatchObject({ id: 'a', base: 3 })
  expect(calls[0].item.urls).toEqual(['https://example.com', 'https://new.io'])
  await p.addSiteTo('https://example.com/', 'v', 'a') // already saved: no push
  expect(calls.length).toBe(1)
  await expect(p.addSiteTo('https://new.io/', 'v', 'n')).rejects.toThrow() // notes are not logins
})

test('prepareItem keeps totp on every item type', () => {
  for (const type of ['login', 'card', 'note', 'identity'] as const) {
    expect(prepareItem({ ...blankItem(type), title: 't', totp: ' JBSWY3DPEHPK3PXP ' }).totp).toBe('JBSWY3DPEHPK3PXP')
  }
})

import { asArchived, asFavorite, asRestored, asTrashed, isDirty, moveInList, newField, normalizeUrl, NEW_TYPES, TEMPLATES } from '../src/edit.ts'
import * as items from '../src/pass/items.ts'

test('every type gets its template fields with unique ids', () => {
  for (const k of NEW_TYPES) {
    const b = blankItem(k)
    expect(b.fields.map((f) => [f.name, f.kind])).toEqual(TEMPLATES[k])
    expect(new Set(b.fields.map((f) => f.id)).size).toBe(b.fields.length)
  }
  expect(blankItem('card').fields.map((f) => f.kind)).toEqual(['text', 'hidden', 'month', 'hidden', 'pin'])
  expect(blankItem('ssh').fields.map((f) => f.kind)).toContain('ssh_private')
  expect(blankItem('document').fields).toEqual([])
})
test('URL rule: trim, add https, refuse other schemes', () => {
  expect(normalizeUrl('  example.com/a ')).toBe('https://example.com/a')
  expect(normalizeUrl('http://x.io')).toBe('http://x.io')
  expect(normalizeUrl('localhost:3000')).toBe('https://localhost:3000')
  expect(normalizeUrl('   ')).toBe('')
  for (const bad of ['javascript:alert(1)', 'data:text/html,x', 'file:///etc/passwd', 'ftp://x.io', 'mailto:a@b.c']) expect(() => normalizeUrl(bad)).toThrow()
  expect(prepareItem(it({ urls: ['a.io', 'https://a.io'] })).urls).toEqual(['https://a.io'])
  expect(() => prepareItem(it({ urls: ['javascript:x'] }))).toThrow()
})
test('reordering custom fields keeps the objects and ids', () => {
  const a = newField('text', 'A'), b = newField('hidden', 'B'), c = newField('url', 'C')
  const ids = [a.id, b.id, c.id], list = [a, b, c]
  moveInList(list, 0, 2)
  expect(list.map((f) => f.name)).toEqual(['B', 'C', 'A'])
  expect(list[2]).toBe(a)
  moveInList(list, 5, 0)
  expect(new Set(list.map((f) => f.id))).toEqual(new Set(ids))
  const kept = prepareItem(it({ fields: list }))
  expect(kept.fields.map((f) => f.id)).toEqual([b.id, c.id, a.id])
})
test('prepareItem keeps v2 keys, validates month and email, flags requestable', () => {
  const x = prepareItem({ ...it(), favorite: true, tags: [' work ', 'Work', '#a'], trashed: 5, extraKey: 1, fields: [{ id: 'm', name: 'Expiry', kind: 'month', value: '2028-09', requestable: true }] } as Item)
  expect(x).toMatchObject({ favorite: true, tags: ['work', 'a'], trashed: 5, extraKey: 1 })
  expect(x.fields[0]!.requestable).toBe(true)
  expect(() => prepareItem(it({ fields: [{ id: 'm', name: 'Expiry', kind: 'month', value: '9/28' }] }))).toThrow()
  expect(() => prepareItem(it({ fields: [{ id: 'e', name: 'Mail', kind: 'email', value: 'nope' }] }))).toThrow()
})
test('flags and dirty check', () => {
  const a = it()
  expect(asTrashed(a, 7).trashed).toBe(7)
  expect(asRestored(asTrashed(a, 7), 8).trashed).toBeUndefined()
  expect(asArchived(asArchived(a, true, 3), false, 4).archived).toBeUndefined()
  expect(asFavorite(a, true).favorite).toBe(true)
  expect(isDirty(a, { ...a, updated: 99 })).toBe(false)
  expect(isDirty(a, { ...a, title: 'x' })).toBe(true)
})
test('trash, restore, purge, move, favourite go through core at the revision read', async () => {
  const calls: any[] = []
  const core = { s: () => ({ saveItem: async (...a: any[]) => { calls.push(['save', ...a]); return 9 }, deleteItem: async (...a: any[]) => { calls.push(['del', ...a]); return 9 }, moveItem: async (...a: any[]) => { calls.push(['move', ...a]) },
    pullItems: async () => ({ items: [{ id: 'old', revision: 2, deleted: false, item: it({ trashed: 1 }) }, { id: 'new', revision: 3, deleted: false, item: it({ trashed: Date.now() }) }, { id: 'live', revision: 4, deleted: false, item: it() }] }) }), env: {} } as any
  const row = { id: 'a', revision: 3, item: it() }
  await items.trashItem(core, 'v', row)
  expect(calls[0].slice(0, 2)).toEqual(['save', 'v']); expect(calls[0][4]).toBe(3); expect(calls[0][3].trashed).toBeGreaterThan(0)
  await items.restoreItem(core, 'v', { ...row, item: asTrashed(row.item) })
  expect(calls[1][3].trashed).toBeUndefined()
  await items.setFavorite(core, 'v', row, true); expect(calls[2][3].favorite).toBe(true)
  await items.purgeItem(core, 'v', row); expect(calls[3]).toEqual(['del', 'v', 'a', 3])
  await items.moveItem(core, 'v', 'w', 'a'); expect(calls[4]).toEqual(['move', 'v', 'w', 'a'])
  expect(await items.purgeTrash(core, 'v')).toBe(1)
  expect(calls[5]).toEqual(['del', 'v', 'old', 2])
})

test('prepareItem round-trips tags, sections and flags', () => {
  const draft = it({ tags: ['Work', 'work', ' mail '], sections: [{ id: 's', name: ' Extra ', fields: [{ id: 'k', name: 'Key', kind: 'text', value: 'v' }] }],
    favorite: true, pinned: true, archived: 5, trashed: 6 })
  const out = prepareItem(draft, 9)
  expect(out.sections?.[0]?.name).toBe('Extra')
  expect(out.sections?.[0]?.fields[0]?.value).toBe('v')
  expect(out.tags?.length).toBeGreaterThan(0)
  expect([out.favorite, out.pinned, out.archived, out.trashed]).toEqual([true, true, 5, 6])
})
