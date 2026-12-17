import { expect, test } from 'bun:test'
import { createBroker, isInpageFrame } from '../src/broker.ts'
import type { Host, Sender } from '../src/broker.ts'
import { Pass } from '../../ui/src/pass.ts'
import type { Env, Item, KV, SessionLike } from '../../ui/src/pass.ts'
import { autoUnlockFor } from '../src/inpage/kit.ts'

const EXT = 'abcdefghijklmnopabcdefghijklmnop'
const BASE = `chrome-extension://${EXT}/`
const kv = (): KV => {
  const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
const login = (title: string, url: string, pw: string): Item => ({
  type: 'login', title, urls: [url], notes: '', created: 1, updated: 2,
  fields: [{ id: 'u', name: 'Username', kind: 'text', value: 'me' }, { id: 'p', name: 'Password', kind: 'hidden', value: pw }],
})
const saved: any[][] = []
async function unlockedPass() {
  let unlocked = false
  const sess = {
    createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
    signIn: async () => 'signed_in', verifySecondFactor: async () => {},
    unlockWithRecoveryPhrase: async () => { unlocked = true }, unlockSealed: () => { unlocked = true },
    lock: () => { unlocked = false }, signOut: () => {}, isSignedIn: () => true, isUnlocked: () => unlocked,
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }],
    pullItems: async () => ({ revision: 1, items: [
      { id: 'bank', revision: 1, deleted: false, item: login('Bank', 'https://bank.example', 'bank-secret') },
      { id: 'shop', revision: 1, deleted: false, item: login('Shop', 'https://shop.example', 'shop-secret') }] }),
    saveItem: async (...a: any[]) => { saved.push(a); return 1 }, deleteItem: async () => 1, free() {},
  } as unknown as SessionLike
  const env: Env = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => sess, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array() }
  const p = new Pass(env)
  await p.signIn('a@b.c', 'pw'); await p.unlockWithPhrase('x', 'pw')
  return p
}
function setup() {
  const sent: any[] = []
  const host: Host = { extId: EXT, pageUrl: (p) => BASE + p, store: kv(), settings: kv(), activeWebTab: async () => undefined, sendToTab: async (tab, msg) => { sent.push({ tab, msg }); return { ok: true } } }
  return { host, sent }
}
const call = (b: ReturnType<typeof createBroker>, m: any, s: Sender) => new Promise<any>((res) => { if (!b.onMessage(m, s, res)) res('REFUSED') })
const TAB = 'https://shop.example/login'
const content: Sender = { id: EXT, url: TAB, frameId: 0, tab: { id: 7, url: TAB } }
// A frame's sender has no tab URL to rely on (it needs the tabs permission); the worker knows the page from the content script's opening.
const frame = (tab = 7): Sender => ({ id: EXT, url: BASE + 'inpage.html', frameId: 3, tab: { id: tab } })
const TOK = 'k'.repeat(32)
/** What content.ts and the frame do at an open: the record with its token, then the frame showing the token. */
const openFrame = async (b: ReturnType<typeof createBroker>, open: any = OPEN, f: Sender = frame()) => { await call(b, { t: 'frameOpen', open, token: TOK }, content); return call(b, { t: 'frameInit', token: TOK }, f) }
const OPEN = { card: 'suggest', role: 'password', gesture: 'click', autoUnlock: false }

const OPEN_ = OPEN
test('searchAll, fillOther and framePin are the frame\'s alone', async () => {
  const { host } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  await openFrame(b, OPEN_)
  for (const m of [{ t: 'searchAll', q: 'b' }, { t: 'fillOther', vaultId: 'v', id: 'bank' }, { t: 'framePin', pin: '123456' }]) {
    expect(await call(b, m, content)).toBe('REFUSED')
    expect(await call(b, m, { id: EXT, url: 'https://evil.example/', frameId: 2, tab: { id: 7, url: TAB } })).toBe('REFUSED')
  }
})

test('search covers the whole vault and marks logins saved for another site', async () => {
  const { host } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  await openFrame(b, OPEN_)
  const all = await call(b, { t: 'searchAll', q: '' }, frame())
  expect(all.items.map((i: any) => [i.title, i.other, i.hosts])).toEqual([['Bank', true, 'bank.example'], ['Shop', false, 'shop.example']])
  expect((await call(b, { t: 'searchAll', q: 'ban' }, frame())).items.map((i: any) => i.title)).toEqual(['Bank'])
  expect(JSON.stringify(all)).not.toContain('secret')
})

test('fill of another site\'s login: plain fill leaves the site alone, remember adds it', async () => {
  saved.length = 0
  const { host, sent } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  await openFrame(b, OPEN_)
  expect((await call(b, { t: 'fill', vaultId: 'v', id: 'bank' }, frame())).ok).toBe(false) // a plain fill still refuses another site
  const r = await call(b, { t: 'fillOther', vaultId: 'v', id: 'bank', at: 5 }, frame())
  expect(r.ok).toBe(true); expect(JSON.stringify(r)).not.toContain('bank-secret')
  expect(sent[0].msg.ev).toEqual({ t: 'fill', username: 'me', password: 'bank-secret', at: 5 })
  expect(saved.length).toBe(0)
  const r2 = await call(b, { t: 'fillOther', vaultId: 'v', id: 'bank', remember: true }, frame())
  expect(r2.remembered).toBe(true)
  expect(saved.length).toBe(1)
  expect(saved[0]![2].urls).toEqual(['https://bank.example', 'https://shop.example'])
})

test('the frame gets the password and the vaults of a pending save, the content script does not', async () => {
  saved.length = 0
  const { host } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  await openFrame(b, OPEN_)
  await call(b, { t: 'submitted', username: 'me', password: 'fresh-pw' }, content)
  expect(JSON.stringify(await call(b, { t: 'pending' }, frame()))).not.toContain('fresh-pw')
  const r = await call(b, { t: 'pending', full: true }, frame())
  expect(r.offer.kind).toBe('update'); expect(r.offer.password).toBe('fresh-pw'); expect(r.offer.before).toBe('shop-secret'); expect(r.offer.vaults).toEqual([{ id: 'v', name: 'P' }])
  // Save as new into the picked vault
  expect((await call(b, { t: 'save', asNew: true, vaultId: 'v' }, frame())).ok).toBe(true)
  expect(saved.length).toBe(1); expect(saved[0]![0]).toBe('v'); expect(saved[0]![2].fields[1].value).toBe('fresh-pw')
  expect((await call(b, { t: 'save', vaultId: 'nope' }, frame())).ok).toBe(false)
})
