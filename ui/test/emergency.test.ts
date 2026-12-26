import { expect, test } from 'bun:test'
import { canOpen, confirmWithSafety } from '../src/app/emergency.ts'
import { emergencyCodes, emergencyConfirm, emergencyInvite, emergencyList, emergencyOpen, emergencyRemove } from '../src/pass/emergency.ts'

const spy = () => { const calls: unknown[][] = []; return { calls, pass: { emergencyConfirm: async (...a: unknown[]) => { calls.push(a); return true } } } }

test('UI confirm is refused until the number was shown, matched, and its key fingerprint is known', async () => {
  for (const [seen, ok, fp] of [[false, false, 'fp'], [false, true, 'fp'], [true, false, 'fp'], [true, true, '']] as const) {
    const s = spy()
    await expect(confirmWithSafety(s.pass, 'g1', seen, ok, fp)).rejects.toThrow()
    expect(s.calls).toEqual([])
  }
  const s = spy()
  await confirmWithSafety(s.pass, 'g1', true, true, 'fp1')
  expect(s.calls).toEqual([['g1', true, 'fp1', undefined]])
})

/** A core whose wasm session logs every call, with a KV that holds the sealed pin blob. */
function fake(opts: { rows?: unknown[]; email?: string; codes?: boolean } = {}) {
  const log: string[] = []
  const kv: Record<string, unknown> = { peers: { me: 'blob' } }
  let dirty = false
  const s = {
    ownUserId: async () => 'me', peersSaved: () => { dirty = false },
    peersClear: () => { log.push('clear') }, peersLoad: (b: string) => { log.push('load:' + b) }, peersDirty: () => dirty, peersBlob: () => 'new',
    peersList: () => [{ email: 'bob@x.nl', user_id: 'u2' }],
    peerRepin: async (e: string, u: string, c: boolean, f: string) => { log.push(`repin:${e}:${u}:${c}:${f}`) },
    emergencyConfirm: async (id: string, c: boolean, f: string) => { log.push(`confirm:${id}:${c}:${f}`); dirty = true; return opts.codes ?? true },
    emergencyCodes: async (id: string, allow: boolean) => { log.push(`codes:${id}:${allow}`) },
    emergencyInvite: async () => { rows.push({ id: 'new1', email: '', mine: true, wait_days: 7, status: 'invited' }) },
    emergencyList: async () => rows,
  }
  const rows: unknown[] = [...(opts.rows ?? [])]
  const core = { s: () => s, email: async () => opts.email ?? 'me@x.nl',
    env: { local: { get: async (k: string[]) => Object.fromEntries(k.map((x) => [x, kv[x]])), set: async (o: Record<string, unknown>) => { Object.assign(kv, o); log.push('save') } } } } as never
  return { core, log, kv }
}

test('confirm loads the pin store first, passes compared + key fingerprint, and saves the pins after', async () => {
  const f = fake()
  await emergencyConfirm(f.core, 'g1', true, 'fp9')
  expect(f.log).toEqual(['clear', 'load:blob', 'confirm:g1:true:fp9', 'save'])
})

test('confirm with a repin pins the new key before sealing', async () => {
  const f = fake()
  await emergencyConfirm(f.core, 'g1', true, 'fp2', 'Bob@x.nl')
  expect(f.log.slice(2, 4)).toEqual(['repin:bob@x.nl:u2:true:fp2', 'confirm:g1:true:fp2'])
})

test('the pass layer refuses confirm without the explicit match or fingerprint', async () => {
  const f = fake()
  await expect(emergencyConfirm(f.core, 'g1', false, 'fp')).rejects.toThrow()
  await expect(emergencyConfirm(f.core, 'g1', true, '')).rejects.toThrow()
  expect(f.log).toEqual([])
})

test('inviting your own address is refused; a typed address stays on the pending row', async () => {
  const f = fake()
  await expect(emergencyInvite(f.core, 'ME@x.nl', 7)).rejects.toThrow()
  await emergencyInvite(f.core, ' Anna@x.nl ', 7)
  expect((await emergencyList(f.core))[0]!.email).toBe('anna@x.nl')
})

test('times come from the server fields and the open button waits for release', () => {
  const now = 1_000_000_000_000
  const g = { state: 'requested', waitDays: 7, releaseAt: now + 5000, mailPending: false }
  expect(canOpen(g, now)).toBe(false)
  expect(canOpen({ ...g, releaseAt: now - 1 }, now)).toBe(true)
  expect(canOpen({ ...g, releaseAt: now - 1, mailPending: true }, now)).toBe(false)
  expect(canOpen({ ...g, state: 'released' }, now)).toBe(true)
  expect(canOpen({ ...g, state: 'active' }, now)).toBe(false)
})

test('the opened vaults leave out the account entry, in every vault, and keep the rest', async () => {
  const entry = { type: 'login', bb_account: true, title: 'Beebeeb Pass', fields: [{ id: 'f', name: 'x', kind: 'hidden', value: 'SECRET-FIELD' }] }
  const login = (title: string, over = {}) => ({ type: 'login', title, fields: [{ id: 'p', name: 'password', kind: 'password', value: 'pw' }], ...over })
  const { core } = fake()
  Object.assign((core as unknown as { s(): object }).s(), { emergencyOpen: async () => [
    { vault_id: 'v1', name: 'Personal', items: [['a', entry], ['b', login('Shop', { totp: 'otpauth://totp/x' })], ['c', login('Beebeeb Pass')]] },
    { vault_id: 'v2', name: 'Work', items: [['d', entry], ['e', login('Mail')]] },
    { vault_id: 'v3', name: 'Only the entry', items: [['f', entry]] },
  ] })
  const got = (await emergencyOpen(core as never, 'g1')) as unknown as { name: string; items: { id: string; item: { totp?: string } }[] }[]
  expect(got.map((v) => [v.name, v.items.map((i) => i.id)])).toEqual([['Personal', ['b', 'c']], ['Work', ['e']], ['Only the entry', []]])
  expect(got[0]!.items[0]!.item.totp).toBe('otpauth://totp/x')
  expect(JSON.stringify(got)).not.toContain('SECRET-FIELD')
})

test('an opened item says when its code is not included, and when it is a Beebeeb account', async () => {
  const item = { type: 'login', title: 'x', fields: [], urls: [] }
  const { core } = fake()
  Object.assign((core as unknown as { s(): object }).s(), { emergencyOpen: async () => [
    { vault_id: 'v1', name: 'Personal', items: [['a', item], ['b', item], ['c', item]], held: ['a'], account: ['b'] }] })
  const [v] = (await emergencyOpen(core as never, 'g1')) as unknown as { items: { id: string; held?: boolean; account?: boolean }[] }[]
  expect(v!.items.map((i) => [i.id, i.held, i.account])).toEqual([['a', true, false], ['b', false, true], ['c', false, false]])
})

test('the list says whether codes are included; not known stays undefined, with travel mode as the reason', async () => {
  const g = { email: 'bob@x.nl', mine: true, wait_days: 7, status: 'active' }
  const f = fake({ rows: [{ ...g, id: 'a', codes: true }, { ...g, id: 'b', codes: false }, { ...g, id: 'c', codes: null, travel: true }, { ...g, id: 'd' }] })
  expect((await emergencyList(f.core)).map((x) => [x.codes, x.travel])).toEqual([[true, false], [false, false], [undefined, true], [undefined, false]])
})

test('confirm says whether codes were included, and emergencyCodes passes the choice on', async () => {
  expect(await emergencyConfirm(fake().core, 'g1', true, 'fp')).toBe(true)
  const f = fake({ codes: false })
  expect(await emergencyConfirm(f.core, 'g1', true, 'fp')).toBe(false)
  await emergencyCodes(f.core, 'g1', true)
  expect(f.log.at(-1)).toBe('codes:g1:true')
})

test('the opened vaults leave out what is in Trash, as the iPhone and the desktop do', async () => {
  const login = (over = {}) => ({ type: 'login', title: 'x', fields: [], urls: [], ...over })
  const { core } = fake()
  Object.assign((core as unknown as { s(): object }).s(), { emergencyOpen: async () => [
    { vault_id: 'v1', name: 'Personal', items: [['a', login()], ['b', login({ trashed: 1_700_000_000_000 })], ['c', login({ trashed: null })], ['d', login({ archived: true })]] }] })
  const [v] = (await emergencyOpen(core as never, 'g1')) as unknown as { items: { id: string }[] }[]
  expect(v!.items.map((i) => i.id)).toEqual(['a', 'c', 'd'])
})

test('a removed grant that is gone already counts as removed; any other refusal does not', async () => {
  const { core } = fake()
  const s = (core as unknown as { s(): Record<string, unknown> }).s()
  s.emergencyRemove = async () => { throw new Error('http 404: {"error":"not_found"}') }
  await emergencyRemove(core as never, 'g1')
  s.emergencyRemove = async () => { throw new Error('network: no answer') }
  await expect(emergencyRemove(core as never, 'g1')).rejects.toThrow('network')
})
