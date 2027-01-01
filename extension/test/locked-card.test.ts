import { expect, test } from 'bun:test'
import { createBroker } from '../src/broker.ts'
import type { Host, Sender } from '../src/broker.ts'
import { Pass } from '../../ui/src/pass.ts'
import type { Env, KV, SessionLike } from '../../ui/src/pass.ts'

// The locked card offers what this person has. Without a paired desktop app there is no fingerprint:
// with a PIN the yellow button is PIN beside Use password; without a PIN the yellow button is Use password alone,
// and the foot has only "Never on this site". autoUnlock only asks the system when a desktop app is paired; a
// "not_paired" answer redraws the card without a fingerprint and without opening the popup. Same tiny DOM as popup-cold.test.ts.

class El {
  children: El[] = []
  listeners: Record<string, (ev?: any) => void> = {}
  attrs: Record<string, string> = {}
  className = ''
  text = ''
  value = ''
  type = ''
  inputMode = ''
  maxLength = 0
  autocomplete = ''
  focused = false
  style: Record<string, string> = {}
  constructor(public tag: string) {}
  append(...k: (El | string)[]) { for (const x of k) { if (typeof x === 'string') this.text += x; else this.children.push(x) } }
  replaceChildren(...k: (El | string)[]) { this.children = []; this.text = ''; this.append(...k) }
  addEventListener(n: string, f: (ev?: any) => void) { this.listeners[n] = f }
  setAttribute(k: string, v: string) { this.attrs[k] = v }
  removeAttribute(k: string) { delete this.attrs[k] }
  focus() { this.focused = true }
  get textContent(): string { return this.text }
  set textContent(v: string) { this.text = v }
  querySelector(sel: string): El | null { return queryAll(this, sel)[0] ?? null }
  querySelectorAll(sel: string): El[] { return queryAll(this, sel) }
  all(): El[] { return [this, ...this.children.flatMap((c) => c.all())] }
  get content(): string { return this.text + ' ' + this.children.map((c) => c.content).join(' ') }
}
const matches = (e: El, p: string): boolean => p.startsWith('.') ? e.className.split(' ').includes(p.slice(1)) : e.tag === p
const queryAll = (root: El, sel: string): El[] => {
  let found = [root] as El[]
  for (const p of sel.trim().split(/\s+/)) {
    const next: El[] = []
    for (const el of found) for (const c of el.all().slice(1)) { if (matches(c, p) && !next.includes(c)) next.push(c) }
    found = next
  }
  return found
}
// Real descendant lookup: collect matches under each subtree without duplicates.
const buttons = (root: El, scope: string): El[] => {
  const box = root.querySelector(scope)
  return box ? box.all().slice(1).filter((e: El) => e.tag === 'button') : []
}

const g = globalThis as any
const makeDom = () => {
  const doc = { createElement: (t: string) => new El(t), createElementNS: (_n: string, t: string) => new El(t), getElementById: () => null, body: new El('body'), addEventListener() {} }
  g.document = doc
}
const tick = () => new Promise((r) => setTimeout(r, 10))

/** Load locked.ts fresh with a fake chrome whose frame replies are given by `reply`. */
async function loadCard(reply: (m: any) => any) {
  makeDom()
  const sent: any[] = []
  g.chrome = {
    runtime: {
      sendMessage: (m: any, cb?: (r: any) => void) => { sent.push(m); const r = reply(m); if (cb) cb(r) },
    },
  }
  const mod = await import(`../src/inpage/locked.ts?t=${Math.random()}`)
  return { lockedCard: mod.lockedCard as typeof import('../src/inpage/locked.ts').lockedCard, sent }
}
const ctx = (autoUnlock = false) => {
  let mounted: any = null
  const c = { open: { autoUnlock } as any, mount: (x: any) => { mounted = x }, redraw() {} }
  return { c, get mounted() { return mounted } }
}
const replyBase = (m: any) => {
  if (m.t === 'frameUnlock') return { ok: true }
  if (m.t === 'openPopup' || m.t === 'never' || m.t === 'frameEvent' || m.t === 'framePin') return { ok: true }
  return { ok: true }
}

test('without a desktop app and with a PIN: yellow PIN, then Use password, no fingerprint, foot only Never', async () => {
  const { lockedCard } = await loadCard(replyBase)
  const card = lockedCard(ctx().c, 'locked', undefined, { host: 'bank.example', pin: true, desktop: false }) as unknown as El
  const acts = buttons(card, '.acts')
  expect(acts.map((b) => b.content.trim().replace(/\s+/g, ' '))).toEqual(['PIN', 'Use password'])
  expect(acts[0].className).toContain('primary')
  expect(acts[1].className).not.toContain('primary')
  expect(card.querySelector('.es')?.textContent ?? '').toBe('Unlock to fill your login for bank.example.')
  const foot = buttons(card, '.lf')
  expect(foot.map((b) => b.content.trim())).toEqual(['Never on this site'])
  expect(card.content).not.toMatch(/Touch ID|Windows Hello|Desktop app/)
})

test('without a desktop app and without a PIN: only yellow Use password and Never', async () => {
  const { lockedCard } = await loadCard(replyBase)
  const card = lockedCard(ctx().c, 'locked', undefined, { host: 'bank.example', pin: false, desktop: false }) as unknown as El
  const acts = buttons(card, '.acts')
  expect(acts.map((b) => b.content.trim())).toEqual(['Use password'])
  expect(acts[0].className).toContain('primary')
  expect(buttons(card, '.lf').map((b) => b.content.trim())).toEqual(['Never on this site'])
  expect(card.content).not.toMatch(/Touch ID|Windows Hello|Desktop app/)
})

test('desktop paired: the fingerprint button first as before, PIN second', async () => {
  const { lockedCard } = await loadCard(replyBase)
  const card = lockedCard(ctx().c, 'locked', undefined, { host: 'bank.example', pin: true, desktop: true }) as unknown as El
  const acts = buttons(card, '.acts')
  expect(acts.length).toBe(2)
  expect(acts[0].className).toContain('primary')
  expect(acts[0].content).not.toContain('PIN')
  expect(acts[1].content.trim()).toBe('PIN')
  expect(buttons(card, '.lf').map((b) => b.content.trim())).toEqual(['Use password', 'Never on this site'])
})

test('autoUnlock with no desktop app and a PIN opens the PIN field, no system question', async () => {
  const { lockedCard, sent } = await loadCard(replyBase)
  const { c } = ctx(true)
  const card = lockedCard(c, 'locked', undefined, { host: 'bank.example', pin: true, desktop: false }) as unknown as El
  const inp = card.querySelector('.pin')
  expect(inp).not.toBeNull()
  expect(inp!.className).toContain('pin')
  expect(card.content).not.toMatch(/Touch ID|Windows Hello|Desktop app/)
  expect(buttons(card, '.lf').map((b) => b.content.trim())).toEqual(['Use password', 'Never on this site'])
  await tick()
  expect((inp as any).focused).toBe(true)
  expect(sent.some((m) => m.t === 'frameUnlock')).toBe(false)
  expect(c.open.autoUnlock).toBe(false)
})

test('autoUnlock with a desktop app asks the system; not_paired redraws the card without the popup', async () => {
  const { lockedCard, sent } = await loadCard((m) => m.t === 'frameUnlock' ? { ok: false, error: 'not_paired' } : { ok: true })
  const { c } = ctx(true)
  const card = lockedCard(c, 'locked', undefined, { host: 'bank.example', pin: true, desktop: true }) as unknown as El
  await tick()
  expect(sent.filter((m) => m.t === 'frameUnlock').length).toBe(1)
  expect(sent.some((m) => m.t === 'openPopup')).toBe(false)
  const acts = buttons(card, '.acts')
  expect(acts.map((b) => b.content.trim().replace(/\s+/g, ' '))).toEqual(['PIN', 'Use password'])
  expect(acts[0].className).toContain('primary')
  expect(buttons(card, '.lf').map((b) => b.content.trim())).toEqual(['Never on this site'])
  expect(card.content).not.toMatch(/Touch ID|Windows Hello|Desktop app/)
})

const EXT = 'abcdefghijklmnopabcdefghijklmnop'
const BASE = `chrome-extension://${EXT}/`
const kv = (): KV => {
  const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
async function lockedPass() {
  const sess = {
    createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
    signIn: async () => 'signed_in', verifySecondFactor: async () => {}, unlockWithRecoveryPhrase: async () => {}, unlockSealed: () => {},
    lock: () => {}, signOut: () => {}, isSignedIn: () => true, isUnlocked: () => false,
    listVaults: async () => [], pullItems: async () => ({ revision: 1, items: [] }),
    saveItem: async () => 1, deleteItem: async () => 1, free() {},
  } as unknown as SessionLike
  const env: Env = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => sess, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array() }
  const p = new Pass(env)
  Object.assign(p, { state: async () => 'locked', lockInfo: async () => ({ pin: true }), neverOfferList: async () => [] })
  return p
}
const call = (b: ReturnType<typeof createBroker>, m: any, s: Sender) => new Promise<any>((res) => { if (!b.onMessage(m, s, res)) res('REFUSED') })
const content = (url = 'https://shop.example/login'): Sender => ({ id: EXT, url, frameId: 0, tab: { id: 7, url } })

test('list reply for a locked Pass carries desktop from the stored pairing record, without asking the app', async () => {
  const settings = kv()
  const host: Host = { extId: EXT, pageUrl: (p) => BASE + p, store: kv(), settings, activeWebTab: async () => undefined, sendToTab: async () => ({ ok: true }) }
  const sentAsk: any[] = []
  const desktop = { status: async () => { sentAsk.push('status'); return { paired: true } }, unlock: async () => { sentAsk.push('unlock'); return 'ok' } } as any
  const b = createBroker(await lockedPass(), host, desktop, { healthQuietMs: 0 })
  const r1 = await call(b, { t: 'list' }, content())
  expect(r1.state).toBe('locked')
  expect(r1.desktop).toBe(false)
  expect(r1.pin).toBe(true)
  expect(sentAsk).toEqual([])
  await settings.set({ desktop_pair: new Uint8Array([1, 2, 3]) })
  const r2 = await call(b, { t: 'list' }, content())
  expect(r2.desktop).toBe(true)
  const r3 = await call(b, { t: 'listKind', kind: 'totp' }, content())
  expect(r3.desktop).toBe(true)
  expect(r3.pin).toBe(true)
  expect(sentAsk).toEqual([])
})
