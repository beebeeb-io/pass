import { expect, test } from 'bun:test'
import { Locked, Pass } from '../src/pass.ts'
import { filterItems, groupByLetter } from '../src/list.ts'
import type { Env, Item, KV, SessionLike } from '../src/pass.ts'

const PHRASE = 'one two three'
const kv = (): KV & { d: Record<string, any> } => {
  const d: Record<string, any> = {}
  return { d, get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
const item = (title: string, type: Item['type'] = 'login'): Item =>
  ({ type, title, fields: [{ id: '1', name: 'Username', kind: 'text', value: 'a@b.c' }], urls: ['https://x.io'], notes: '', created: 1, updated: 2 })

function env() {
  const local = kv()
  const clip: string[] = []
  const log: string[] = []
  let alarm = false
  const fake = (): SessionLike => {
    let signed = false, unlocked = false
    return {
      createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
      // Like the real session: a password sign-in never unlocks. Only the sealed key or the phrase does.
      signIn: async (email, pw) => {
        if (pw === 'bad') throw new Error('invalid_credentials')
        signed = true
        return pw === '2fa' ? 'second_factor' : 'signed_in'
      },
      verifySecondFactor: async () => {},
      unlockWithRecoveryPhrase: async (ph) => { if (ph !== PHRASE) throw new Error('bad phrase'); unlocked = true },
      unlockSealed: (b, pw) => {
        if (new TextDecoder().decode(b) !== `sealed:${pw === '2fa' ? 'pw' : pw}`) throw new Error('wrong_password')
        unlocked = true
      },
      lock: () => void (unlocked = false),
      signOut: () => { signed = false; unlocked = false; log.push('signOut') },
      isSignedIn: () => signed, isUnlocked: () => unlocked,
      listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'Personal', icon: '' }],
      pullItems: async () => ({ revision: 1, items: [
        { id: 'a', revision: 1, deleted: false, item: item('Zed') }, { id: 'b', revision: 1, deleted: true, item: null },
        { id: 'c', revision: 1, deleted: false, item: item('apple') }] }),
      saveItem: async () => 1, deleteItem: async () => 1,
      free: () => void log.push('free'),
    }
  }
  const e: Env = {
    local, fetch: (async () => new Response('{}')) as any,
    makeSession: async () => fake(), scheduleLock() { alarm = true }, cancelLock() { alarm = false },
    writeClipboard: async (t) => void clip.push(t),
    sealMasterKey: async (_ph, pw) => new TextEncoder().encode(`sealed:${pw}`),
  }
  return { e, local, clip, log, alarm: () => alarm }
}

const setup = async (p: Pass, pw = 'pw') => { await p.signIn('a@b.c', pw); await p.unlockWithPhrase(PHRASE, pw) }

test('sign-in alone never unlocks; the phrase does, once; then the password is enough', async () => {
  const { e, alarm } = env()
  const p = new Pass(e)
  expect(await p.state()).toBe('signed-out')
  expect(await p.signIn('a@b.c', 'pw')).toBe('signed_in')
  expect(await p.state()).toBe('locked')
  expect(await p.needsPhrase()).toBe(true)
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
  await expect(p.unlockWithPhrase('wrong words', 'pw')).rejects.toThrow('bad phrase')
  expect(await p.state()).toBe('locked')
  await p.unlockWithPhrase(PHRASE, 'pw')
  expect(await p.state()).toBe('unlocked')
  expect(alarm()).toBe(true)
  expect((await p.vaults())[0]!.name).toBe('Personal')
  await p.lock()
  expect(alarm()).toBe(false)
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
  expect(await p.needsPhrase()).toBe(false)
  await p.unlock('pw')
  expect(await p.state()).toBe('unlocked')
})

test('a wrong password never opens the vault: a server typo is rejected, a changed password discards the stale key', async () => {
  const { e, local } = env()
  const p = new Pass(e)
  await setup(p)
  await p.lock()
  await expect(p.signIn('a@b.c', 'bad')).rejects.toThrow('invalid_credentials')
  expect(await p.state()).toBe('signed-out')
  // The server accepts 'other' (password changed elsewhere), but it cannot open the sealed key: stale, still locked.
  expect(await p.signIn('a@b.c', 'other')).toBe('signed_in')
  expect(await p.state()).toBe('locked')
  expect(await p.staleKey()).toBe(true)
  expect(local.d.sealed).toBeUndefined()
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
})

test('failed sign-in leaves nothing behind', async () => {
  const { e, local } = env()
  const p = new Pass(e)
  await expect(p.signIn('a@b.c', 'bad')).rejects.toThrow('invalid_credentials')
  expect(await p.state()).toBe('signed-out')
})

test('sign-out wipes the session and the account', async () => {
  const { e, local, log } = env()
  const p = new Pass(e)
  await setup(p)
  await p.signOut()
  expect(log).toEqual(['signOut', 'free'])
  expect(await p.state()).toBe('signed-out')
  expect(await p.email()).toBe('')
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
  expect(local.d.email).toBeUndefined()
  expect(local.d.sealed).toBeUndefined()
})

test('persisted: email and the password-sealed blob only; no token, no bare key, no phrase', async () => {
  const { e, local } = env()
  await setup(new Pass(e))
  expect(Object.keys(local.d).sort()).toEqual(['device_id', 'email', 'sealed'])
  expect(JSON.stringify(local.d)).not.toContain(PHRASE)
})

test('items skips deleted; filter, sort and group', async () => {
  const { e, clip } = env()
  const p = new Pass(e)
  await setup(p)
  const rows = await p.items('v')
  expect(rows.length).toBe(2)
  expect(filterItems(rows, 'all', '').map((r) => r.item.title)).toEqual(['apple', 'Zed'])
  expect(filterItems(rows, 'note', '')).toEqual([])
  expect(filterItems(rows, 'all', 'ZED').length).toBe(1)
  expect(groupByLetter(filterItems(rows, 'all', '')).map(([l]) => l)).toEqual(['A', 'Z'])
  await p.copy('secret')
  expect(clip).toEqual(['secret'])
})

import { recentRows, siteRows, subtitle, usageKey } from '../src/list.ts'
const f = (name: string, value: string, kind = 'text') => ({ id: name, name, kind, value })
test('card and identity subtitles use the real importer field names', () => {
  const card = { ...item('Visa', 'card'), fields: [f('Cardholder', 'A B'), f('Brand', 'Visa'), f('Number', '4111 1111 1111 1234', 'hidden'), f('Expiry', '04/2030'), f('Security code', '123', 'hidden')] }
  expect(subtitle(card)).toBe('Visa · •••• 1234 · exp 04/2030')
  const id = { ...item('Me', 'identity'), fields: [f('Name', 'Ada L'), f('Email', 'a@b.c', 'email'), f('Address', 'Main 1, Town')] }
  expect(subtitle(id)).toBe('Ada L · a@b.c')
})
test('subtitle falls back to the translated type name, never the raw key', () => {
  expect(subtitle({ ...item('DL', 'driver_licence'), urls: [], fields: [] })).toBe('Driver licence')
  expect(subtitle({ ...item('K', 'api_credential'), urls: [], fields: [] })).toBe('API credential')
})
test('recent and per-site rows', () => {
  const rows = [{ id: 'a', revision: 1, item: item('A') }, { id: 'b', revision: 1, item: { ...item('B'), urls: ['https://y.io'] } }]
  expect(siteRows(rows, 'https://x.io/login').map((r) => r.id)).toEqual(['a'])
  expect(recentRows(rows, { a: { 'x.io': 1000 }, b: { 'y.io': 2000, app: 500 }, gone: { 'z.io': 9000 }, c: {} }).map((r) => r.id)).toEqual(['b', 'a'])
  expect(recentRows(rows, { a: { k: 10 }, b: { k: 20 } }, 1).map((r) => r.id)).toEqual(['b'])
  expect(usageKey(rows[1]!.item, 'https://www.X.io/login')).toBe('x.io')
  expect(usageKey(rows[1]!.item)).toBe('y.io')
  expect(usageKey({ urls: [] })).toBe('app')
})

test('sign-out sweeps recent:* keys', async () => {
  const { e, local } = env()
  ;(local as any).keys = async () => Object.keys(local.d)
  local.d['recent:v1'] = ['a']; local.d.email = 'x'
  await new Pass(e).signOut()
  expect(Object.keys(local.d)).toEqual([])
})

test('every PassApi method on Pass has a proxy op, and the driver is credential-less', async () => {
  const { POPUP_OPS } = await import('../../extension/src/messages.ts')
  const worker = ['constructor', 'matches', 'allLogins', 'findLogin', 'addSiteTo', 'fillData', 'saveDecision', 'saveLogin', 'updatePassword', 'copy', 'linkCancel', 'declineInvite', 'knowsEmail', 'signUpMinLength']
  const methods = Object.getOwnPropertyNames(Pass.prototype).filter((m) => !worker.includes(m))
  expect(methods.filter((m) => !(POPUP_OPS as readonly string[]).includes(m))).toEqual([])
  expect(methods.length).toBeGreaterThan(80)
})

import { moveItem } from '../src/pass/vaults.ts'
test('moveItem calls the core with (from, to, id) and rejects a same-vault or unsupported move', async () => {
  const calls: string[][] = []
  const core = (s: object) => ({ s: () => s }) as never
  await moveItem(core({ moveItem: async (...a: string[]) => void calls.push(a) }), 'a', 'b', 'i1')
  expect(calls).toEqual([['a', 'b', 'i1']])
  await expect(moveItem(core({ moveItem: async () => {} }), 'a', 'a', 'i1')).rejects.toThrow()
  await expect(moveItem(core({}), 'a', 'b', 'i1')).rejects.toThrow()
})

test('autofill password update, site add and a restore each reach the shares, through the one call queue', async () => {
  const { e } = env()
  const pushed: string[] = []
  let active = 0, overlap = false
  const base = e.makeSession
  e.makeSession = async (...a: any[]) => {
    const s: any = await (base as any)(...a)
    s.pushItemShares = async (v: string, i: string) => { active++; overlap ||= active > 1; await new Promise((r) => setTimeout(r, 5)); pushed.push(`${v}/${i}`); active-- ; return 1 }
    s.restoreRevision = async () => 7
    const pull = s.pullItems
    s.pullItems = async (...x: any[]) => { active++; overlap ||= active > 1; await new Promise((r) => setTimeout(r, 5)); active--; return pull(...x) }
    return s
  }
  const p = new Pass(e)
  await setup(p)
  await Promise.all([p.vaults(), p.items('v')]) // wrapped session
  await p.updatePassword('https://x.io/login', 'v', 'a', 'new-pw')
  expect(pushed).toEqual(['v/a'])
  await p.addSiteTo('https://other.io/', 'v', 'a')
  expect(pushed).toEqual(['v/a', 'v/a'])
  expect(await p.restoreRevision('v', 'a', 1)).toBe(7)
  expect(pushed).toEqual(['v/a', 'v/a', 'v/a'])
  await Promise.all([p.items('v'), p.saveItem('v', 'a', item('Zed'), 1)])
  expect(overlap).toBe(false)
  expect(pushed.length).toBe(4)
})

test('a failed share push does not fail the save', async () => {
  const { e } = env()
  const base = e.makeSession
  e.makeSession = async (...a: any[]) => { const s: any = await (base as any)(...a); s.pushItemShares = async () => { throw new Error('boom') }; return s }
  const p = new Pass(e)
  await setup(p)
  expect(typeof (await p.saveItem('v', 'a', item('Zed'), 1))).toBe('number')
})

test('totp() on a locked vault throws Locked and never counts as activity', async () => {
  const { e } = env()
  let touched = 0
  const p = new Pass({ ...e, totpState: async () => ({ code: '1', remaining: 1, period: 30, digits: 6 }) as any })
  await setup(p)
  const core = (p as any).core
  const t0 = core.touch.bind(core)
  core.touch = () => { touched++; t0() }
  await p.totp('X')
  expect(touched).toBe(0)
  await p.lock()
  await expect(p.totp('X')).rejects.toBeInstanceOf(Locked)
  expect(touched).toBe(0)
})
