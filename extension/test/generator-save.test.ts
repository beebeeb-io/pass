import { expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'
import { createBroker } from '../src/broker.ts'
import type { Host, Sender } from '../src/broker.ts'
import { Pass } from '../../ui/src/pass.ts'
import type { Env, Item, KV, SessionLike } from '../../ui/src/pass.ts'
import { classify } from '../../ui/src/detect.ts'
import { PassSession, initSync } from '../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js'

void PassSession; void initSync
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


// pass-ext-feel-15: a generated password ends as ONE login with the user name, wherever the page asks for it.
const fixtureRoles = (f: string) => [...readFileSync(new URL('./fixtures/' + f, import.meta.url), 'utf8').matchAll(/<input([^>]*)>/g)].map((m) => {
  const a = (n: string) => new RegExp(n + '="([^"]*)"').exec(m[1])?.[1] ?? ''
  return classify({ type: a('type') || 'text', name: a('name'), id: '', autocomplete: a('autocomplete'), placeholder: '', label: '', maxLength: -1, inputMode: '', splitBox: false, credsInForm: true })
})
test('fixtures: each sign-up page has a user-name field and a new-password field', () => {
  for (const f of ['signup-onepage.html', 'signup-email-after.html', 'signup-two-step.html']) {
    const r = fixtureRoles(f)
    expect(r).toContain('username'); expect(r).toContain('new-password')
  }
})
async function flow(steps: (b: ReturnType<typeof createBroker>, site: Sender, pw: string) => Promise<any>) {
  const saved: any[] = []
  const { host } = setup()
  const pass = await unlockedPass({ saveItem: async (_v: string, _id: string, _r: number, item: any) => { saved.push(item); return 1 } })
  pass.generate = async () => 'Gen-x7Qp2mZk9Lw'
  const b = createBroker(pass, host, undefined, { healthQuietMs: 0 })
  const site = page('https://new.example/signup', 9)
  const pw = (await call(b, { t: 'generate' }, site)).password
  const offer = await steps(b, site, pw)
  expect(offer).toMatchObject({ kind: 'new', username: 'ann@beebeeb.io' })
  expect((await call(b, { t: 'save' }, site)).ok).toBe(true)
  expect(saved.length).toBe(1)
  const f = Object.fromEntries(saved[0].fields.map((x: any) => [x.name, x.value]))
  expect(Object.values(f)).toContain('ann@beebeeb.io'); expect(Object.values(f)).toContain(pw)
}
test('one page: email before the password', () => flow(async (b, s, pw) => (await call(b, { t: 'submitted', username: 'ann@beebeeb.io', password: pw }, s)).offer))
test('email after the password: click capture sends it, the lost-name repeat submit keeps it', () => flow(async (b, s, pw) => {
  const first = await call(b, { t: 'submitted', username: 'ann@beebeeb.io', password: pw }, s)
  await call(b, { t: 'submitted', username: '', password: pw }, s)
  return first.offer
}))
test('two steps: step 1 sends the name without a password, step 2 sends the password without a name', () => flow(async (b, s, pw) => {
  expect((await call(b, { t: 'submitted', username: 'ann@beebeeb.io', password: '' }, s)).offer).toBeUndefined()
  return (await call(b, { t: 'submitted', username: '', password: pw }, s)).offer
}))
