import { expect, test } from 'bun:test'
import { createBroker, isInpageFrame } from '../src/broker.ts'
import type { Host, Sender } from '../src/broker.ts'
import { Pass } from '../../ui/src/pass.ts'
import type { Env, Item, KV, SessionLike } from '../../ui/src/pass.ts'
import { autoUnlockFor } from '../src/inpage/kit.ts'
import { readFileSync } from 'node:fs'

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
    saveItem: async () => 1, deleteItem: async () => 1, free() {},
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

test('isInpageFrame: only inpage.html of this extension in a sub-frame of a tab', () => {
  const { host } = setup()
  expect(isInpageFrame(host, frame())).toBe(true)
  expect(isInpageFrame(host, content)).toBe(false) // the top frame is the content script
  expect(isInpageFrame(host, { ...frame(), frameId: 0 })).toBe(false)
  expect(isInpageFrame(host, { ...frame(), url: 'chrome-extension://0fab981b-c465-4645-9cb9-1655ebf1d1ce/inpage.html' })).toBe(true) // use_dynamic_url
  expect(isInpageFrame(host, { ...frame(), url: 'https://evil.example/inpage.html' })).toBe(false)
  expect(isInpageFrame(host, { ...frame(), url: BASE + 'popup.html' })).toBe(false)
  expect(isInpageFrame(host, { ...frame(), id: 'other' })).toBe(false)
  expect(isInpageFrame(host, { id: EXT, url: BASE + 'inpage.html', frameId: 3 })).toBe(false) // no tab
})

test('the frame lists logins for the site of its tab, never one the page names', async () => {
  const { host } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  expect((await call(b, { t: 'list' }, frame())).ok).toBe(false) // nothing opened it
  await openFrame(b, OPEN)
  const r = await call(b, { t: 'list', site: 'https://bank.example', url: 'https://bank.example/' }, frame())
  expect(r.items.map((i: any) => i.title)).toEqual(['Shop'])
  // a sub-frame of the page itself (a page iframe) is refused
  expect(await call(b, { t: 'list' }, { id: EXT, url: 'https://evil.example/', frameId: 2, tab: { id: 7, url: TAB } })).toBe('REFUSED')
  expect(await call(b, { t: 'list' }, { ...frame(), url: BASE + 'popup.html' })).toBe('REFUSED')
})

test('a pick in the frame: the login goes to the tab\'s content script, the frame\'s reply holds no secret', async () => {
  const { host, sent } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  await openFrame(b, OPEN)
  const r = await call(b, { t: 'fill', vaultId: 'v', id: 'shop', at: 123 }, frame())
  expect(r.ok).toBe(true)
  expect(JSON.stringify(r)).not.toContain('shop-secret')
  expect(sent).toEqual([{ tab: 7, msg: { t: 'frameEvent', ev: { t: 'fill', username: 'me', password: 'shop-secret', at: 123 } } }])
  // the content script's own fill call (before the card moved) still answers it directly
  expect((await call(b, { t: 'fill', vaultId: 'v', id: 'shop' }, content)).data.password).toBe('shop-secret')
})

test('frame opening: only the content script writes it, only the frame reads it, per tab', async () => {
  const { host } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  const open = OPEN
  expect(await call(b, { t: 'frameOpen', open, token: TOK }, frame())).toBe('REFUSED')
  expect(await call(b, { t: 'frameInit', token: TOK }, content)).toBe('REFUSED')
  expect((await call(b, { t: 'frameInit', token: TOK }, frame())).ok).toBe(false)
  expect((await call(b, { t: 'frameOpen', open, token: TOK }, content)).ok).toBe(true)
  expect(await call(b, { t: 'frameInit', token: TOK }, frame(8))).toEqual({ ok: false, error: 'unavailable' })
  expect(await call(b, { t: 'frameInit', token: TOK }, frame())).toEqual({ ok: true, open })
})

test('frame events are relayed to the tab; the frame cannot submit page input', async () => {
  const { host, sent } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  await openFrame(b, OPEN)
  expect((await call(b, { t: 'frameUnlock' }, frame())).error).toBe('not_paired')
  await call(b, { t: 'frameEvent', ev: { t: 'close', back: true } }, frame())
  expect(sent).toEqual([{ tab: 7, msg: { t: 'frameEvent', ev: { t: 'close', back: true } } }])
  expect(await call(b, { t: 'frameEvent', ev: { t: 'close' } }, content)).toBe('REFUSED')
  expect(await call(b, { t: 'submitted', username: 'a', password: 'b' }, frame())).toBe('REFUSED')
})

test('autoUnlock: only a real click or focus in a login field, and only before it was tried on this page', () => {
  expect(autoUnlockFor('click', 'password', false)).toBe(true)
  expect(autoUnlockFor('focus', 'username', false)).toBe(true)
  expect(autoUnlockFor('none', 'password', false)).toBe(false)
  expect(autoUnlockFor('click', 'otp', false)).toBe(false)
  expect(autoUnlockFor('click', null, false)).toBe(false)
  expect(autoUnlockFor('click', 'password', true)).toBe(false)
})

test('manifest: idle permission, inpage.html web-accessible; build ships the frame', () => {
  const m = JSON.parse(readFileSync(new URL('../manifest.json', import.meta.url), 'utf8'))
  expect(m.permissions).toContain('idle')
  expect(m.web_accessible_resources.some((r: any) => r.resources.includes('inpage.html'))).toBe(true)
  const build = readFileSync(new URL('../build.ts', import.meta.url), 'utf8')
  expect(build).toContain("'src/inpage/frame.ts'")
  expect(build.match(/inpage\.html/g)!.length).toBeGreaterThanOrEqual(2)
})

test('page DOM holds no card: content.ts makes no input and no vault list, and the frame page has no inline script or style', () => {
  const src = readFileSync(new URL('../src/content.ts', import.meta.url), 'utf8')
  expect(src).not.toMatch(/createElement\(\s*['"`]input/)
  expect(src).not.toContain("t: 'list'")
  expect(src).not.toContain("t: 'fill'")
  expect(src).toContain("chrome.runtime.getURL('inpage.html')")
  const html = readFileSync(new URL('../inpage.html', import.meta.url), 'utf8')
  expect(html).not.toMatch(/<script(?![^>]*\bsrc=)/)
  expect(html).not.toContain('style=')
  for (const f of ['frame', 'suggest', 'locked', 'prompt', 'otp-card', 'kit']) expect(readFileSync(new URL(`../src/inpage/${f}.ts`, import.meta.url), 'utf8')).not.toContain('innerHTML')
})

// board/evidence/pass-ext-feel/review/extension.md #1: a frame the page embedded itself (it can read the extension base URL) must get nothing.
test('a page-made inpage.html iframe is not bound: no init, no search, no fill, no unlock', async () => {
  const { host, sent } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  await call(b, { t: 'frameOpen', open: { ...OPEN, autoUnlock: true }, token: TOK }, content)
  const evil: Sender = { ...frame(), frameId: 9, documentId: 'evil-doc' }
  expect((await call(b, { t: 'frameInit' }, evil)).ok).toBe(false) // no token
  expect((await call(b, { t: 'frameInit', token: 'x'.repeat(32) }, evil)).ok).toBe(false) // wrong token
  for (const m of [{ t: 'searchAll', q: 'b' }, { t: 'fillOther', vaultId: 'v', id: 'bank' }, { t: 'fill', vaultId: 'v', id: 'shop' }, { t: 'frameUnlock' }, { t: 'frameEvent', ev: { t: 'size', h: 1 } }])
    expect((await call(b, m, evil)).ok).toBe(false)
  expect(sent).toEqual([])
  // the real frame still binds, once; autoUnlock is handed out once only
  const real: Sender = { ...frame(), frameId: 3, documentId: 'real-doc' }
  expect((await call(b, { t: 'frameInit', token: TOK }, real)).open.autoUnlock).toBe(true)
  expect((await call(b, { t: 'frameInit', token: TOK }, evil)).ok).toBe(false) // one use
  expect((await call(b, { t: 'frameInit', token: TOK }, real)).ok).toBe(false)
  expect((await call(b, { t: 'searchAll', q: 'b' }, real)).ok).toBe(true)
  expect((await call(b, { t: 'searchAll', q: 'b' }, evil)).ok).toBe(false)
  expect((await call(b, { t: 'searchAll', q: 'b' }, { ...real, documentId: 'other-doc' })).ok).toBe(false)
  // the tab left the page the card was opened for
  expect((await call(b, { t: 'searchAll', q: 'b' }, { ...real, tab: { id: 7, url: 'https://evil.example/' } })).ok).toBe(false)
  // close drops the record
  await call(b, { t: 'frameEvent', ev: { t: 'close' } }, real)
  expect((await call(b, { t: 'searchAll', q: 'b' }, real)).ok).toBe(false)
})
