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
  const local = kv()
  const clip: string[] = []
  const log: string[] = []
  let alarm = false
  const fake = (): SessionLike => {
    let signed = false, unlocked = false
    return {
      signIn: async (email, pw) => {
        if (pw === 'bad') throw new Error('invalid_credentials')
        signed = true; unlocked = pw !== '2fa'
        return pw === '2fa' ? 'second_factor' : 'signed_in'
      },
      verifySecondFactor: async () => void (unlocked = true),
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
  }
  return { e, local, clip, log, alarm: () => alarm }
}

test('sign in → unlocked; lock → signed-out of the worker; unlock signs in again', async () => {
  const { e, alarm } = env()
  const p = new Pass(e)
  expect(await p.state()).toBe('signed-out')
  expect(await p.signIn('a@b.c', 'pw')).toBe('signed_in')
  expect(await p.state()).toBe('unlocked')
  expect(alarm()).toBe(true)
  expect((await p.vaults())[0]!.name).toBe('Personal')
  await p.lock()
  expect(alarm()).toBe(false)
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
  expect(await p.email()).toBe('a@b.c')
  await p.unlock('pw')
  expect(await p.state()).toBe('unlocked')
})

test('second factor: locked until verified', async () => {
  const { e } = env()
  const p = new Pass(e)
  expect(await p.signIn('a@b.c', '2fa')).toBe('second_factor')
  expect(await p.state()).toBe('locked')
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
  await p.verifySecondFactor('123456')
  expect(await p.state()).toBe('unlocked')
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
  await p.signIn('a@b.c', 'pw')
  await p.signOut()
  expect(log).toEqual(['signOut', 'free'])
  expect(await p.state()).toBe('signed-out')
  expect(await p.email()).toBe('')
  await expect(p.vaults()).rejects.toBeInstanceOf(Locked)
  expect(local.d.email).toBeUndefined()
})

test('only the email is persisted: no token, no key', async () => {
  const { e, local } = env()
  await new Pass(e).signIn('a@b.c', 'pw')
  expect(Object.keys(local.d)).toEqual(['email'])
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
