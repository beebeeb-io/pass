import { expect, test } from 'bun:test'
import { createBroker, isPopup } from '../src/broker.ts'
import { pickNewPassword } from '../src/detect.ts'
import type { Host, Sender } from '../src/broker.ts'
import { Pass } from '../../ui/src/pass.ts'
import type { Env, Item, KV, SessionLike } from '../../ui/src/pass.ts'
import { savedFor } from '../../ui/src/app/pick.ts'
import { readFileSync } from 'node:fs'
import { remotePass } from '../src/remote.ts'
import { PassSession, initSync } from '../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js'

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
async function unlockedPass(extra: object = {}, local: KV = kv()) {
  let unlocked = false
  const sess: SessionLike = {
    createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
    signIn: async () => 'signed_in', verifySecondFactor: async () => {},
    unlockWithRecoveryPhrase: async () => { unlocked = true }, unlockSealed: () => { unlocked = true },
    lock: () => { unlocked = false }, signOut: () => {}, isSignedIn: () => true, isUnlocked: () => unlocked,
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }],
    pullItems: async () => ({ revision: 1, items: [
      { id: 'bank', revision: 1, deleted: false, item: login('Bank', 'https://bank.example', 'bank-secret') },
      { id: 'shop', revision: 1, deleted: false, item: login('Shop', 'https://shop.example', 'shop-secret') }] }),
    saveItem: async () => 1, deleteItem: async () => 1, free() {}, ...extra,
  } as SessionLike
  const env: Env = { local, fetch: (async () => new Response('{}')) as any, makeSession: async () => sess, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array() }
  const p = new Pass(env)
  await p.signIn('a@b.c', 'pw'); await p.unlockWithPhrase('x', 'pw')
  return p
}
function setup(active?: { tab: number; url: string }) {
  const sent: any[] = []
  const host: Host = {
    extId: EXT, pageUrl: (p) => BASE + p, store: kv(), settings: kv(),
    activeWebTab: async () => active,
    sendToTab: async (tab, msg) => { sent.push({ tab, msg }); return { ok: true } },
  }
  return { host, sent }
}
const call = (b: ReturnType<typeof createBroker>, m: any, s: Sender) =>
  new Promise<any>((res) => { if (!b.onMessage(m, s, res)) res('REFUSED') })

const page = (url: string, tab = 7): Sender => ({ id: EXT, url, frameId: 0, tab: { id: tab, url } })
const popup: Sender = { id: EXT, url: BASE + 'popup.html' }

test('isPopup: popup.html and vault.html (with or without a tab) pass; a web page or foreign extension does not', () => {
  const { host } = setup()
  expect(isPopup(host, popup)).toBe(true)
  expect(isPopup(host, { id: EXT, url: BASE + 'vault.html' })).toBe(true)
  expect(isPopup(host, { id: EXT, url: BASE + 'vault.html', tab: { id: 3 } })).toBe(true)
  expect(isPopup(host, { id: EXT, url: BASE + 'popup.html', tab: { id: 3 } })).toBe(true)
  expect(isPopup(host, { id: EXT, url: 'https://evil.example/' + 'popup.html', tab: { id: 3 } })).toBe(false)
  expect(isPopup(host, page('https://shop.example/login'))).toBe(false)
  expect(isPopup(host, { id: EXT, url: BASE + 'background.js' })).toBe(false)
  expect(isPopup(host, { id: 'otherextension', url: BASE + 'popup.html' })).toBe(false)
  expect(isPopup(host, { id: EXT })).toBe(false)
})

test('a content script cannot use popup ops, pick ops, or ask for everything', async () => {
  const { host, sent } = setup({ tab: 7, url: 'https://shop.example/login' })
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  const web = page('https://shop.example/login')
  for (const op of ['items', 'vaults', 'fillPick', 'pickTarget', 'allLogins', 'findLogin', 'matches', 'totp'])
    expect(await call(b, { t: 'popup', op, args: ['v', 'bank', 'shop.example'] }, web)).toBe('REFUSED')
  expect(sent).toEqual([])
  // "all" / "any" shaped requests get nothing beyond this site's own logins, and never a secret
  for (const m of [{ t: 'all' }, { t: 'any' }, { t: 'listAll' }, { t: 'fill', vaultId: '*', id: '*' }, { t: 'fill', vaultId: 'v' }]) {
    const r = await call(b, m, web)
    expect(JSON.stringify(r)).not.toContain('secret')
    expect(r === 'REFUSED' || r.ok === false || r.data === undefined).toBe(true)
  }
  const l = await call(b, { t: 'list', all: true, vaultId: '*' }, web)
  expect(l.items.map((i: any) => i.title)).toEqual(['Shop'])
  expect(JSON.stringify(l)).not.toContain('secret')
})

test('cross-site fill from a content script is refused; same-site works', async () => {
  const { host } = setup()
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  const bad = await call(b, { t: 'fill', vaultId: 'v', id: 'bank' }, page('https://shop.example/login'))
  expect(bad.ok).toBe(false)
  expect(bad.data).toBeUndefined()
  expect(JSON.stringify(bad)).not.toContain('bank-secret')
  const ok = await call(b, { t: 'fill', vaultId: 'v', id: 'shop' }, page('https://shop.example/login'))
  expect(ok.data).toEqual({ username: 'me', password: 'shop-secret' })
  // a frame other than the top one, a sender without a tab and plain http on a real host are ignored
  expect(await call(b, { t: 'fill', vaultId: 'v', id: 'shop' }, { ...page('https://shop.example/'), frameId: 2 })).toBe('REFUSED')
  expect(await call(b, { t: 'fill', vaultId: 'v', id: 'shop' }, { id: EXT, url: 'https://shop.example/' })).toBe('REFUSED')
  expect(await call(b, { t: 'fill', vaultId: 'v', id: 'shop' }, page('http://shop.example/'))).toBe('REFUSED')
})

test('popup pick: confirmed host is checked, fill data goes to that tab only', async () => {
  const { host, sent } = setup({ tab: 7, url: 'https://shop.example/login' })
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  expect((await call(b, { t: 'popup', op: 'pickTarget', args: [] }, popup)).value).toEqual({ host: 'shop.example', url: 'https://shop.example/login' })
  const stale = await call(b, { t: 'popup', op: 'fillPick', args: ['v', 'bank', 'other.example'] }, popup)
  expect(stale.ok).toBe(false)
  expect(sent).toEqual([])
  const ok = await call(b, { t: 'popup', op: 'fillPick', args: ['v', 'bank', 'shop.example'] }, { id: EXT, url: BASE + 'vault.html', tab: { id: 3 } })
  expect(ok.ok).toBe(true)
  expect(sent).toEqual([{ tab: 7, msg: { t: 'fillpick', origin: 'https://shop.example', username: 'me', password: 'bank-secret' } }])
  expect((await call(b, { t: 'popup', op: 'fillPick', args: [1, 2, 3] }, popup)).ok).toBe(false)
})

test('vault tab falls back to the last web tab the content script talked from', async () => {
  const { host, sent } = setup(undefined)
  const b = createBroker(await unlockedPass(), host, undefined, { healthQuietMs: 0 })
  const vaultTab: Sender = { id: EXT, url: BASE + 'vault.html', tab: { id: 3 } }
  expect((await call(b, { t: 'popup', op: 'pickTarget', args: [] }, vaultTab)).value).toBeNull()
  await call(b, { t: 'list' }, page('https://shop.example/login', 9))
  expect((await call(b, { t: 'popup', op: 'pickTarget', args: [] }, vaultTab)).value.host).toBe('shop.example')
  await call(b, { t: 'popup', op: 'fillPick', args: ['v', 'bank', 'shop.example'] }, vaultTab)
  expect(sent[0].tab).toBe(9)
})

test('login saved for the target site needs no confirmation', () => {
  expect(savedFor({ urls: ['https://shop.example'] }, 'https://shop.example/login')).toBe(true)
  expect(savedFor({ urls: ['https://bank.example'] }, 'https://shop.example/login')).toBe(false)
})

test('popup passkey finish ops decode the base64 PRF bytes before they reach Pass', async () => {
  const { host } = setup()
  const seen: any[] = []
  const fake = { lock: async () => {}, signOut: async () => {}, state: async () => 'locked', passkeyEnrollFinish: async (...a: any[]) => void seen.push(['enroll', ...a]), passkeyUnlockFinish: async (...a: any[]) => void seen.push(['unlock', ...a]) } as unknown as Pass
  const b = createBroker(fake, host, undefined, { healthQuietMs: 0 })
  const prf = new Uint8Array(32).map((_, i) => i + 1)
  const b64 = btoa(String.fromCharCode(...prf))
  expect((await call(b, { t: 'popup', op: 'passkeyEnrollFinish', args: ['cred', b64] }, popup)).ok).toBe(true)
  expect((await call(b, { t: 'popup', op: 'passkeyUnlockFinish', args: [b64] }, popup)).ok).toBe(true)
  expect(seen[0][1]).toBe('cred'); expect(Array.from(seen[0][2])).toEqual(Array.from(prf))
  expect(Array.from(seen[1][1])).toEqual(Array.from(prf))
  expect(await call(b, { t: 'popup', op: 'passkeyUnlockFinish', args: [] }, popup)).toEqual({ ok: false, error: 'expected base64 bytes' })
})

// ---- the PRF output from the vault tab to the real wasm ----
test('vault tab passkey enrol: a 32-byte PRF crosses messaging and seals through the real wasm passkeySeal', async () => {
  initSync({ module: readFileSync(new URL('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm_bg.wasm', import.meta.url)) })
  const real = new PassSession(new Uint8Array(32).fill(7), async () => ({ status: 404, body: '{}' }))
  const sealed: Uint8Array[] = []
  const local = kv()
  const pass = await unlockedPass({ passkeyEnrollOptions: () => real.passkeyEnrollOptions(), passkeySeal: (prf: Uint8Array, id: string) => { sealed.push(prf); return real.passkeySeal(prf, id) } }, local)
  const { host } = setup()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  // chrome.runtime.sendMessage carries JSON only: a Uint8Array would arrive as a plain object
  ;(globalThis as any).chrome = { runtime: { sendMessage: (m: unknown) => call(b, JSON.parse(JSON.stringify(m)), { id: EXT, url: BASE + 'vault.html', tab: { id: 3 } }) } }
  const prf = new Uint8Array(32).map((_, i) => 200 + i)
  const credentialId = 'AQIDBAUGBwgJCgsMDQ4PEA'
  const wa = { create: async () => ({ attestationJson: '{}', credentialId, prf, prfEnabled: true }), get: async () => { throw new Error('unused') } }
  try {
    await remotePass(wa as any).enrollPasskey()
    expect(sealed.length).toBe(1)
    expect(sealed[0]).toBeInstanceOf(Uint8Array)
    expect(Array.from(sealed[0]!)).toEqual(Array.from(prf))
    const stored = (await local.get(['passkey'])).passkey
    expect(stored.credentialId).toBe(credentialId)
    expect(stored.record).toBeTruthy()
    // what the bug was: the same wasm call refuses the base64 text and anything that is not 32 bytes
    expect(() => real.passkeySeal(btoa(String.fromCharCode(...prf)) as any, credentialId)).toThrow()
    expect(() => real.passkeySeal(prf.subarray(0, 31), credentialId)).toThrow()
  } finally {
    delete (globalThis as any).chrome
    real.free()
  }
})

// ---- pending plaintext does not outlive the unlocked session ----
const cardMsg = { t: 'submittedCard', number: '4242 4242 4242 4242', name: 'A B', exp: '12/30', csc: '123' }
async function withPending() {
  const { host } = setup()
  const pass = await unlockedPass()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const shop = page('https://shop.example/login', 7), other = page('https://new.example/pay', 8)
  expect((await call(b, { t: 'submitted', username: 'new', password: 'typed-secret' }, shop)).offer.kind).toBe('new')
  expect((await call(b, cardMsg, other)).offer.kind).toBe('newcard')
  const keys = ['pending:7', 'pendingcard:8']
  const got = await host.store.get(keys)
  expect(got['pending:7'].password).toBe('typed-secret')
  expect(got['pendingcard:8'].csc).toBe('123')
  return { host, pass, b, shop, other, keys }
}

test('lock clears the pending password and card from session storage', async () => {
  const { host, pass, keys } = await withPending()
  await pass.lock() // what the popup op, the vault tab and the auto-lock alarm all call
  expect(await host.store.get([...keys, 'pendingTabs'])).toEqual({})
})

test('the popup lock op clears the pending entries too', async () => {
  const { host, b, keys } = await withPending()
  expect((await call(b, { t: 'popup', op: 'lock', args: [] }, popup)).ok).toBe(true)
  expect(await host.store.get(keys)).toEqual({})
})

test('sign-out clears the pending password and card', async () => {
  const { host, pass, keys } = await withPending()
  await pass.signOut()
  expect(await host.store.get([...keys, 'pendingTabs'])).toEqual({})
})

test('a lock that bypassed pass.lock: the next page message drops that tab\'s pending; a new worker drops all', async () => {
  const { host, pass, b, shop, keys } = await withPending()
  ;(pass as any).state = async () => 'locked' // the desktop app locked the session underneath the wrapper
  expect(await call(b, { t: 'pending' }, shop)).toEqual({ ok: true })
  expect(await host.store.get(keys)).toEqual({ 'pendingcard:8': expect.anything() })
  createBroker(pass, host, undefined, { healthQuietMs: 0 }) // service worker restart: locked, same session storage
  await new Promise((r) => setTimeout(r, 10))
  expect(await host.store.get([...keys, 'pendingTabs'])).toEqual({})
})

test('pf-311: overlapping popup calls run one at a time, and the health report is cached per unlock', async () => {
  let active = 0, peak = 0, reports = 0
  const guard = async <T>(v: T): Promise<T> => { peak = Math.max(peak, ++active); await new Promise((r) => setTimeout(r, 2)); active--; return v }
  const pass = await unlockedPass({ healthStart: async () => ({ local: () => ({}), finish: async () => (reports++, {}), free() {} }) })
  ;(pass as any).vaults = () => guard([])
  const { host } = setup()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const send = (op: string, args: unknown[] = []) => call(b, { t: 'popup', op, args }, popup)
  const rs = await Promise.all(Array.from({ length: 20 }, (_, i) => send(i % 2 ? 'vaults' : 'healthReport', i % 2 ? [] : [['v']])))
  expect(rs.every((r) => r.ok)).toBe(true)
  expect(peak).toBe(1)
  expect(reports).toBe(1) // 10 asks, one API round trip
  await send('lock')
  const locked = await send('healthReport', [['v']]) // locked: never served from the cache
  expect(locked.ok).toBe(false)
  expect(reports).toBe(1)
})

test('pf-311: a lock that bypasses the broker (auto-lock) clears the health cache', async () => {
  let reports = 0
  const pass = await unlockedPass({ healthStart: async () => ({ local: () => ({}), finish: async () => (reports++, {}), free() {} }) })
  const { host } = setup()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const ask = () => call(b, { t: 'popup', op: 'healthReport', args: [['v']] }, popup)
  expect((await ask()).ok).toBe(true)
  expect((await ask()).ok).toBe(true)
  expect(reports).toBe(1)
  await pass.lock() // what the alarm does
  expect((await ask()).ok).toBe(false)
  await pass.signIn('a@b.c', 'pw'); await pass.unlockWithPhrase('x', 'pw')
  expect((await ask()).ok).toBe(true)
  expect(reports).toBe(2) // fresh after the unlock
})

test('Check again asks again', async () => {
  let reports = 0
  const again: boolean[] = []
  const pass = await unlockedPass({ healthStart: async () => ({ local: () => ({}), finish: async (a: boolean) => { again.push(a); reports++; return {} }, free() {} }) })
  const { host } = setup()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 60_000 }) // it does not wait for a quiet moment either
  const ask = () => call(b, { t: 'popup', op: 'healthReport', args: [['v'], true] }, popup)
  expect((await ask()).ok).toBe(true)
  expect((await ask()).ok).toBe(true)
  expect(reports).toBe(2)
  expect(again).toEqual([true, true])
})

test('a report that began before a change is not kept', async () => {
  let reports = 0
  const ends: Array<() => void> = []
  const pass = await unlockedPass({ healthStart: async () => ({ local: () => ({}), finish: () => new Promise((r) => { reports++; ends.push(() => r({})) }), free() {} }) })
  const { host } = setup()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const ask = () => call(b, { t: 'popup', op: 'healthReport', args: [['v']] }, popup)
  const first = ask()
  while (!ends.length) await Bun.sleep(1)
  expect((await call(b, { t: 'popup', op: 'deleteItem', args: ['v', 'bank', 1] }, popup)).ok).toBe(true)
  const second = ask() // joins the check that runs
  await Bun.sleep(50)
  expect(reports).toBe(1)
  ends[0]!()
  expect([(await first).ok, (await second).ok]).toEqual([true, true])
  const third = ask()
  while (ends.length < 2) await Bun.sleep(1)
  ends[1]!()
  expect((await third).ok).toBe(true)
  expect((await ask()).ok).toBe(true) // this one is kept
  expect(reports).toBe(2)
})

test('a file on its way does not hold up the vault list', async () => {
  let started!: () => void
  const onItsWay = new Promise<void>((r) => { started = r })
  const pass = await unlockedPass({ attachJob: () => ({ upload: () => { started(); return new Promise(() => {}) }, download: async () => new Uint8Array(), free() {} }) })
  const { host } = setup()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  let answered = false
  void call(b, { t: 'popup', op: 'attachUpload', args: ['v', 'bank', 'a.txt', 'text/plain', 'AAAA'] }, popup).then(() => { answered = true })
  await onItsWay
  const r = await call(b, { t: 'popup', op: 'vaults', args: [] }, popup)
  expect(r.ok).toBe(true)
  expect(r.value.map((v: { id: string }) => v.id)).toEqual(['v'])
  expect(answered).toBe(false)
})

test('leave locks only when unlocked and set to Immediately; lock and leave bypass a stuck queue', async () => {
  const { host } = setup()
  let locks = 0, st = 'unlocked', mins = 5
  let release!: () => void
  const fake = { lock: async () => { locks++ }, signOut: async () => {}, state: async () => st, autoLockMinutes: async () => mins,
    vaults: () => new Promise((r) => { release = () => r([]) }) } as unknown as Pass
  const b = createBroker(fake, host, undefined, { healthQuietMs: 0 })
  await call(b, { t: 'popup', op: 'leave', args: [] }, popup); expect(locks).toBe(0)
  mins = 0.05; st = 'locked'
  await call(b, { t: 'popup', op: 'leave', args: [] }, popup); expect(locks).toBe(0)
  st = 'unlocked'
  const slow = call(b, { t: 'popup', op: 'vaults', args: [] }, popup) // holds the serial queue
  await call(b, { t: 'popup', op: 'leave', args: [] }, popup); expect(locks).toBe(1)
  expect((await call(b, { t: 'popup', op: 'lock', args: [] }, popup)).ok).toBe(true)
  release(); await slow
})

test('a worker error carries attemptsLeft to the popup', async () => {
  const { host } = setup()
  const fake = { lock: async () => {}, signOut: async () => {}, state: async () => 'locked', unlockWithPin: async () => { throw Object.assign(new Error('pin_wrong'), { attemptsLeft: 2 }) } } as unknown as Pass
  const b = createBroker(fake, host, undefined, { healthQuietMs: 0 })
  expect(await call(b, { t: 'popup', op: 'unlockWithPin', args: ['1'] }, popup)).toEqual({ ok: false, error: 'pin_wrong', attemptsLeft: 2 })
})

// ---- pass-firefox-06: a generated password ends as one login with the user name ----
test('generate -> submit(username) gives one save offer and one item; a second sign-up with another user name is a second login', async () => {
  const saved: any[] = []
  const { host } = setup()
  const pass = await unlockedPass({ saveItem: async (_v: string, _id: string, _r: number, item: any) => { saved.push(item); return 1 } })
  let n = 0
  pass.generate = async () => `Gen-${++n}-x7Qp2mZk9Lw`
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const site = page('https://new.example/signup', 9)
  const pw = (await call(b, { t: 'generate' }, site)).password
  expect(pw.length).toBeGreaterThan(8)
  expect((await host.store.get(['generated:9']))['generated:9'].password).toBe(pw)
  // the click capture sends the form; the submit event lands without the user name: still one entry, with the name
  const first = await call(b, { t: 'submitted', username: 'ann@beebeeb.io', password: pw }, site)
  expect(first.offer).toMatchObject({ kind: 'new', username: 'ann@beebeeb.io' })
  await call(b, { t: 'submitted', username: '', password: pw }, site)
  expect((await host.store.get(['pending:9']))['pending:9'].username).toBe('ann@beebeeb.io')
  expect((await call(b, { t: 'save' }, site)).ok).toBe(true)
  expect(saved.length).toBe(1)
  expect(await host.store.get(['pending:9', 'generated:9'])).toEqual({})
  // second sign-up, another user name, another generated password
  const pw2 = (await call(b, { t: 'generate' }, site)).password
  expect((await call(b, { t: 'submitted', username: 'bob@beebeeb.io', password: pw2 }, site)).offer.kind).toBe('new')
  await call(b, { t: 'save' }, site)
  expect(saved.length).toBe(2)
  await pass.lock()
  expect(await host.store.get(['generated:9', 'pending:9', 'pendingTabs'])).toEqual({})
})

test('pickNewPassword: two- and three-field change forms capture the new password', () => {
  const f = (v: string, autocomplete = '') => ({ v, autocomplete })
  expect(pickNewPassword([f('old'), f('new')])?.v).toBe('new')
  expect(pickNewPassword([f('old', 'current-password'), f('new', 'new-password')])?.v).toBe('new')
  expect(pickNewPassword([f('old'), f('new'), f('new')])?.v).toBe('new')
  expect(pickNewPassword([f('new', 'new-password'), f('new', 'new-password')])?.v).toBe('new')
  expect(pickNewPassword([f('new', 'new-password'), f('old', 'current-password')])?.v).toBe('new')
  expect(pickNewPassword([f('only')])?.v).toBe('only')
  expect(pickNewPassword([])).toBeUndefined()
})

test('overlapping broker calls are serialised: the usage record of a fill ends before the next message enters the session', async () => {
  const pass = await unlockedPass()
  let inRecord = false, overlap = false
  const rec = pass.recordUse.bind(pass)
  pass.recordUse = async (...a: Parameters<typeof rec>) => { inRecord = true; await new Promise((r) => setTimeout(r, 30)); try { return await rec(...a) } finally { inRecord = false } }
  const state = pass.state.bind(pass)
  pass.state = async () => { if (inRecord) overlap = true; return state() }
  const { host } = setup()
  await host.settings.set({ autofill: { logins: true } }).catch(() => {})
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const web = page('https://bank.example/login')
  inRecord = false; overlap = false
  const fill = call(b, { t: 'fill', vaultId: 'v', id: 'bank' }, web)
  const next = call(b, { t: 'list' }, web) // sent right after, as the code fetch is
  const [f] = await Promise.all([fill, next])
  expect(f.ok).toBe(true)
  expect(overlap).toBe(false)
})

test('fill replies while recordUse is pending (stalled network does not hang the fill)', async () => {
  const pass = await unlockedPass()
  pass.recordUse = () => new Promise(() => {}) // never settles
  const { host } = setup()
  await host.settings.set({ autofill: { logins: true } }).catch(() => {})
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const f = await Promise.race([call(b, { t: 'fill', vaultId: 'v', id: 'bank' }, page('https://bank.example/login')), new Promise((r) => setTimeout(() => r('HUNG'), 2000))]) as any
  expect(f.ok).toBe(true)
  expect(f.data.password).toBe('bank-secret')
})

test('generated:TABID is cleared on tab close and when the desktop app locks us', async () => {
  const pass = await unlockedPass()
  const { host } = setup()
  pass.generate = async () => 'Gen-x7Qp2mZk9Lw'
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  await call(b, { t: 'generate' }, page('https://bank.example/login', 11))
  expect((await host.store.get(['generated:11']))['generated:11']).toBeDefined()
  await b.tabClosed(11)
  expect(await host.store.get(['generated:11'])).toEqual({})
  // desktop lock: the session locks without pass.lock; the onLock hook (or the next message) drops it
  await call(b, { t: 'generate' }, page('https://bank.example/login', 12))
  expect((await host.store.get(['generated:12']))['generated:12']).toBeDefined()
  await pass.lock()
  expect(await host.store.get(['generated:12'])).toEqual({})
})

// Speed: the worker answers match / find from the lists it holds; only the first answer, an own write or an old list without the socket pulls.
test('matches answers from the held lists: no round trip while the socket is up, a pull after our own write, the site check stays', async () => {
  let listed = 0, pulled = 0
  const rows = [{ id: 'a', revision: 1, deleted: false, item: login('Shop', 'https://shop.example', 'pw1') }, { id: 'b', revision: 1, deleted: false, item: login('Bank', 'https://bank.example', 'pw2') }]
  const sess = { isUnlocked: () => true, isSignedIn: () => true, signOut() {}, free() {}, lock() {},
    listVaults: async () => { listed++; return [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }] },
    pullItems: async () => { pulled++; return { revision: 1, items: rows } }, saveItem: async () => 2 } as unknown as SessionLike
  const socks: any[] = []
  const env: Env & { live: any } = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => sess, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    live: { token: () => 't', apiBase: 'http://x/api', wasm: async () => ({ parseLiveEvent: () => null, liveBackoffMs: () => 5, liveUrl: (b: string) => b + '/ws' }),
      webSocket: (url: string) => { const s: any = { url, onopen: null, onmessage: null, onclose: null, onerror: null, close() {} }; socks.push(s); return s } } }
  const pass = new Pass(env)
  ;(pass as any).core.session = sess
  expect((await pass.matches('https://shop.example/login')).map((m) => m.row.id)).toEqual(['a']) // the first answer lists and pulls
  expect([listed, pulled]).toEqual([1, 1])
  await Bun.sleep(5); socks[0].onopen(); await Bun.sleep(5) // the socket is up
  await pass.matches('https://shop.example/') // the (re)connect marked the lists changed: this answer is from the cache, the pull follows it
  await Bun.sleep(20)
  const base = [listed, pulled]
  expect((await pass.matches('https://shop.example/x')).map((m) => m.row.id)).toEqual(['a'])
  expect((await pass.matches('https://evil.example/')).length).toBe(0) // another site gets nothing from the held lists
  expect((await pass.findLogin('v', 'b'))?.row.item.title).toBe('Bank')
  expect([listed, pulled]).toEqual(base)
  await pass.saveItem('v', 'a', login('Shop', 'https://shop.example', 'pw3'), 1) // our own write: the next answer pulls first
  await pass.matches('https://shop.example/')
  expect(pulled).toBe(base[1]! + 1)
})

test('the health report waits for user requests and starts only after a quiet moment', async () => {
  const order: string[] = []
  const pass = { state: async () => 'unlocked', lock: async () => {}, signOut: async () => {}, onLock: () => {}, healthReport: async () => { order.push('health') }, vaults: async () => { order.push('vaults'); return [] } } as unknown as Pass
  const store = kv()
  const b = createBroker(pass, { extId: EXT, pageUrl: (p) => BASE + p, store, settings: kv(), activeWebTab: async () => undefined, sendToTab: async () => undefined }, undefined, { healthQuietMs: 120 })
  const popup: Sender = { id: EXT, url: BASE + 'popup.html' }
  const ask = (op: string, args: unknown[] = []) => new Promise<any>((res) => b.onMessage({ t: 'popup', op, args } as any, popup, res))
  const h = ask('healthReport', [['v']])
  await Bun.sleep(30)
  await ask('vaults') // a user request while the report waits goes first
  expect(order).toEqual(['vaults'])
  await h
  expect(order).toEqual(['vaults', 'health'])
})

test('a state poll does not postpone the health report; a user request still does', async () => {
  let reports = 0
  const pass = await unlockedPass({ healthStart: async () => ({ local: () => ({}), finish: async () => (reports++, {}), free() {} }) })
  const { host } = setup()
  const b = createBroker(pass, host, undefined, { healthQuietMs: 200 })
  const ops = ['state', 'online', 'lastSynced']
  let n = 0
  const poll = setInterval(() => void call(b, { t: 'popup', op: ops[n++ % 3]!, args: [] }, popup), 30)
  const t0 = Date.now()
  const r = await call(b, { t: 'popup', op: 'healthReport', args: [['v']] }, popup)
  clearInterval(poll)
  expect(r.ok).toBe(true)
  expect(reports).toBe(1)
  expect(Date.now() - t0).toBeLessThan(1500)
})

test('state answers while a call runs', async () => {
  const { host } = setup()
  let release!: () => void
  const fake = { state: async () => 'locked', lock: async () => {}, signOut: async () => {},
    vaults: () => new Promise((r) => { release = () => r([]) }) } as unknown as Pass
  const b = createBroker(fake, host, undefined, { healthQuietMs: 0 })
  const slow = call(b, { t: 'popup', op: 'vaults', args: [] }, popup)
  await Bun.sleep(10)
  const r = await Promise.race([call(b, { t: 'popup', op: 'state', args: [] }, popup), Bun.sleep(200).then(() => 'late')])
  expect(r).toEqual({ ok: true, value: 'locked' })
  release(); await slow
})
