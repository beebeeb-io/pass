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
    isSignedIn: () => true, isUnlocked: () => true, unlockWithRecoveryPhrase() {}, unlockSealed() {},
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }],
    pullItems: async () => ({ revision: 1, items: [{ id: 'a', revision: 3, deleted: false, item: it() }, { id: 'n', revision: 1, deleted: false, item: it({ type: 'note', title: 'N', urls: [] }) }] }),
    saveItem: async (v, id, item, base) => { if (opts.conflict) throw new Error('conflict:9'); calls.push({ op: 'save', v, id, item, base }); return base + 1 },
    deleteItem: async (v, id, base) => { if (opts.conflict) throw new Error('conflict:9'); calls.push({ op: 'del', v, id, base }); return base + 1 },
  }
  const e: Env = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => sess, scheduleLock() {}, cancelLock() {},
    writeClipboard: async () => {}, totpState: async (s) => { if (s === 'bad') throw new Error('x'); return { code: '1', remaining: 1, period: 30, digits: 6 } } }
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
