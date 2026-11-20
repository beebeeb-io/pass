import { expect, test } from 'bun:test'
import { b64u } from '../src/passkeys.ts'
import { UV_FRESH_MS } from '../src/passkeys.ts'
import { createVerifier, runPasskey, trackUnlocks, wasmPasskeyProvider, VERIFY_PORT } from '../src/passkeys-bg.ts'
import type { PkIn, PkOut, PkStart, VfIn, VfOut } from '../src/passkeys-bg.ts'
import { Pass } from '../../ui/src/pass.ts'
import { providerDouble } from './passkeys.test.ts'
import type { UvClock } from '../src/passkeys-bg.ts'

const dbl = providerDouble().p

// A Pass with just the vault/item calls the store uses.
function fakePass(state = 'unlocked') {
  const items: { id: string; item: any }[] = []
  return { items, state: async () => state, vaults: async () => [{ id: 'ro', role: 'viewer', name: 'Shared' }, { id: 'v1', role: 'editor', name: 'Mine' }], items_: items,
    createItem: async (v: string, item: unknown) => { items.push({ id: String(items.length), item, v } as any) } } as any
}
function fakePort(url = 'https://webauthn.test/login', frameId = 0, tabUrl = url) {
  const out: PkOut[] = []; let onMsg!: (m: PkStart | PkIn) => void; let onGone: (() => void) | undefined
  const port = { name: 'bb-passkey', sender: { id: 'ext', frameId, url, tab: { url: tabUrl } }, onDisconnect: { addListener(f: () => void) { onGone = f } },
    onMessage: { addListener: (f: typeof onMsg) => { onMsg = f } }, postMessage: (m: PkOut) => { out.push(m) }, disconnect() {} }
  const tick = () => new Promise((r) => setTimeout(r, 20))
  return { port, out, gone: () => onGone?.(), send: async (m: PkStart | PkIn) => { onMsg(m); await tick() } }
}
// Rebinds Pass.items(vaultId): rows of the fake.
const withItems = (p: any) => Object.assign(p, { items: async (v: string) => (v === 'v1' ? p.items_ : []) })
const reqC = { challenge: b64u(Uint8Array.of(1)), rp: { id: 'webauthn.test', name: 'T' }, user: { id: b64u(Uint8Array.of(9)), name: 'ann' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] }

test('worker flow: confirm prompt, register, choose prompt, sign', async () => {
  const pass = withItems(fakePass())
  const a = fakePort(); await runPasskey(pass, dbl, 'ext', a.port as any)
  await a.send({ op: 'create', req: reqC })
  expect(a.out[0]).toEqual({ t: 'confirm', rp: 'webauthn.test', user: 'ann', vault: 'Mine' })
  await a.send({ t: 'ok' })
  expect(a.out[1].t).toBe('cred')
  expect(pass.items_).toHaveLength(1)
  expect(pass.items_[0].item.type).toBe('passkey'); expect(pass.items_[0].v).toBe('v1'); expect(pass.items_[0].item.title).toBe('T')
  const id = (a.out[1] as any).cred.rawId

  const b = fakePort(); await runPasskey(pass, dbl, 'ext', b.port as any)
  await b.send({ op: 'get', req: { challenge: b64u(Uint8Array.of(5)), allowCredentials: [{ id }] } })
  const ch = b.out[0] as Extract<PkOut, { t: 'choose' }>
  expect(ch.options).toEqual([{ id: pass.items_[0].item.passkeys[0].id, user: 'ann', title: 'T' }])
  await b.send({ t: 'pick', id: ch.options[0].id })
  const cred = (b.out[1] as any).cred
  expect(cred.response.signature).toBe('sig')
})

test('worker declines: locked, cancelled, foreign rp, sub-frame, missing wasm', async () => {
  const locked = fakePort(); await runPasskey(withItems(fakePass('locked')), dbl, 'ext', locked.port as any)
  await locked.send({ op: 'create', req: reqC }); expect(locked.out[0].t).toBe('decline')
  const pass = withItems(fakePass())
  const c = fakePort(); await runPasskey(pass, dbl, 'ext', c.port as any)
  await c.send({ op: 'create', req: reqC }); await c.send({ t: 'cancel' })
  expect(c.out[1].t).toBe('decline'); expect(pass.items_).toHaveLength(0)
  const f = fakePort(); await runPasskey(pass, dbl, 'ext', f.port as any)
  await f.send({ op: 'create', req: { ...reqC, rp: { id: 'evil.com' } } }); expect(f.out[0].t).toBe('decline')
  const sub = fakePort('https://webauthn.test/', 3); await runPasskey(pass, dbl, 'ext', sub.port as any)
  await sub.send({ op: 'create', req: reqC }); expect(sub.out[0].t).toBe('decline')
  const miss = fakePort(); await runPasskey(pass, wasmPasskeyProvider(async () => ({})), 'ext', miss.port as any)
  await miss.send({ op: 'create', req: reqC })
  expect(miss.out).toHaveLength(1); expect(miss.out[0]).toMatchObject({ t: 'decline' })
})

test('no prompt and no work while the wasm lacks the passkey exports', async () => {
  const pass = withItems(fakePass())
  const p = fakePort(); await runPasskey(pass, wasmPasskeyProvider(async () => ({})), 'ext', p.port as any)
  await p.send({ op: 'create', req: reqC })
  expect(p.out).toHaveLength(1); expect(p.out[0].t).toBe('decline')
  const g = fakePort(); await runPasskey(pass, wasmPasskeyProvider(async () => ({ passkeyProviderCreate: () => null as any })), 'ext', g.port as any)
  await g.send({ op: 'get', req: { challenge: 'x' } }); expect(g.out.map((m) => m.t)).toEqual(['decline'])
  const ok = wasmPasskeyProvider(async () => ({ passkeyProviderCreate: () => null as any, passkeyProviderGet: () => null as any, passkeyRpIdAllowed: () => true }))
  expect(await ok.ready()).toBe(true)
})

test('choose lists title+user and signs the picked one; excluded and no-writable-vault decline', async () => {
  const pass = withItems(fakePass())
  for (const name of ['ann', 'bob']) {
    const a = fakePort(); await runPasskey(pass, dbl, 'ext', a.port as any)
    await a.send({ op: 'create', req: { ...reqC, user: { id: b64u(Uint8Array.of(name.length)), name } } }); await a.send({ t: 'ok' })
  }
  expect(pass.items_).toHaveLength(2)
  const b = fakePort(); await runPasskey(pass, dbl, 'ext', b.port as any)
  await b.send({ op: 'get', req: { challenge: 'AA', rpId: 'webauthn.test' } })
  const ch = b.out[0] as Extract<PkOut, { t: 'choose' }>
  expect(ch.options.map((o) => [o.user, o.title])).toEqual([['ann', 'T'], ['bob', 'T']])
  const bob = pass.items_[1].item.passkeys[0]
  await b.send({ t: 'pick', id: bob.id })
  expect((b.out[1] as any).cred.id).toBe(bob.credential_id)
  const x = fakePort(); await runPasskey(pass, dbl, 'ext', x.port as any)
  await x.send({ op: 'create', req: { ...reqC, excludeCredentials: [{ id: bob.credential_id }] } })
  expect(x.out.map((m) => m.t)).toEqual(['decline'])
  const ro = Object.assign(withItems(fakePass()), { vaults: async () => [{ id: 'ro', role: 'viewer', name: 'Shared' }] })
  const y = fakePort(); await runPasskey(ro, dbl, 'ext', y.port as any)
  await y.send({ op: 'create', req: reqC }); expect(y.out.map((m) => m.t)).toEqual(['decline'])
})

test('origin comes from sender.url, not sender.tab.url', async () => {
  const pass = withItems(fakePass())
  // frame on webauthn.test inside a tab whose top URL is evil.com: rp webauthn.test is allowed by the frame's own url
  const a = fakePort('https://webauthn.test/login', 0, 'https://evil.com/'); await runPasskey(pass, dbl, 'ext', a.port as any)
  await a.send({ op: 'create', req: reqC }); expect(a.out[0].t).toBe('confirm')
  // tab says webauthn.test but the sender is evil.com: refused
  const b = fakePort('https://evil.com/', 0, 'https://webauthn.test/'); await runPasskey(pass, dbl, 'ext', b.port as any)
  await b.send({ op: 'create', req: reqC }); expect(b.out[0].t).toBe('decline')
})

// ---- honest user_verified: fresh unlock, stale + required, stale + preferred ----
const T0 = 5_000_000
const clockAt = (at?: number): UvClock & { v?: number; e: number } => { const c = { v: at, e: 0, at: () => c.v, mark: (n = T0) => { c.v = n }, epoch: () => c.e }; return c }
/** stepUp as the server does it, plus the Pass lock event (`fire` = any lock path). */
const withStepUp = (pass: any, good = 'pw') => {
  const subs: (() => void)[] = []
  return Object.assign(pass, { stepUp: async (p: string) => { await pass.gate; if (p !== good) throw new Error('bad'); return 'tok' }, onLock: (f: () => void) => { subs.push(f) }, fire: () => subs.forEach((f) => f()) })
}
const req = (userVerification?: string) => ({ ...reqC, userVerification })
const tick = () => new Promise((r) => setTimeout(r, 20))

/** chrome.windows + the verify page's port, as the worker sees them. */
function fakeWindows() {
  const made: { id: number; url: string }[] = []; const removed: number[] = []; let onRemoved!: (id: number) => void
  const win = { create: async (o: { url: string }) => { made.push({ id: 40 + made.length, url: o.url }); return { id: made.at(-1)!.id } },
    remove: async (id: number) => { removed.push(id) }, onRemoved: { addListener: (f: typeof onRemoved) => { onRemoved = f } } }
  return { win, made, removed, close: (id: number) => onRemoved(id) }
}
const PAGE = 'chrome-extension://ext/vault.html'
function verifyPort(url: string, windowId: number | undefined, id = 'ext') {
  const out: VfOut[] = []; let onMsg!: (m: VfIn) => void; let onGone!: () => void; let gone = false
  const port = { name: VERIFY_PORT, sender: { id, url, tab: { windowId } }, onMessage: { addListener: (f: typeof onMsg) => { onMsg = f } }, onDisconnect: { addListener: (f: typeof onGone) => { onGone = f } },
    postMessage: (m: VfOut) => { out.push(m) }, disconnect: () => { gone = true } }
  return { port, out, gone: () => gone, send: async (m: VfIn) => { onMsg(m); await tick() }, drop: () => onGone() }
}
const nonceOf = (url: string) => url.split('#verify=')[1]!
/** A stale + required create, up to the open verify window. */
async function toVerify(pass: any, d = providerDouble()) {
  const w = fakeWindows(), clock = clockAt(T0 - UV_FRESH_MS - 1)
  const v = createVerifier(pass, clock, 'ext', (p) => `chrome-extension://ext/${p}`, w.win as any, () => T0)
  const a = fakePort()
  await runPasskey(pass, d.p, 'ext', a.port as any, clock, () => T0, (rp) => v.ask(rp))
  await a.send({ op: 'create', req: req('required') }); await a.send({ t: 'ok' })
  expect(a.out.map((m) => m.t)).toEqual(['confirm', 'verify'])
  expect(w.made).toHaveLength(0) // the window opens only on the card's button
  await a.send({ t: 'ok' })
  expect(w.made).toHaveLength(1); expect(w.made[0].url.startsWith(`${PAGE}#verify=`)).toBe(true)
  const page = verifyPort(w.made[0].url, w.made[0].id)
  v.onConnect(page.port as any)
  return { a, d, w, v, clock, page, nonce: nonceOf(w.made[0].url) }
}

test('UV: unlocked within 5 minutes signs with user_verified=true and asks nothing', async () => {
  const d = providerDouble(), pass = withItems(fakePass())
  const a = fakePort(); await runPasskey(pass, d.p, 'ext', a.port as any, clockAt(T0 - 60_000), () => T0)
  await a.send({ op: 'create', req: req('required') }); await a.send({ t: 'ok' })
  expect(a.out.map((m) => m.t)).toEqual(['confirm', 'cred'])
  expect(d.calls.at(-1)).toMatchObject({ fn: 'create', uv: true })
})

test('UV: stale + required opens the verify window; wrong then right password there signs with user_verified=true', async () => {
  const { a, d, w, clock, page, nonce } = await toVerify(withStepUp(withItems(fakePass())))
  await page.send({ t: 'hello', nonce })
  expect(page.out).toEqual([{ t: 'ready', rp: 'webauthn.test' }])
  expect(d.calls.some((c) => c.fn === 'create')).toBe(false)
  await page.send({ t: 'secret', password: 'nope' })
  expect(page.out.at(-1)).toEqual({ t: 'wrong', left: 2 }); expect(clock.v).not.toBe(T0)
  await page.send({ t: 'secret', password: 'pw' })
  expect(page.out.at(-1)).toEqual({ t: 'ok' })
  expect(a.out.at(-1)!.t).toBe('cred'); expect(d.calls.at(-1)).toMatchObject({ fn: 'create', uv: true }); expect(clock.v).toBe(T0)
  expect(w.removed).toEqual([40])
})

test('UV: the page port cannot carry a password, and the card can decline', async () => {
  const d = providerDouble(), pass = withStepUp(withItems(fakePass()))
  let asked = 0, stepUps = 0
  pass.stepUp = async () => { stepUps++; return 'tok' }
  const b = fakePort(); await runPasskey(pass, d.p, 'ext', b.port as any, clockAt(undefined), () => T0, () => { asked++; return { done: Promise.resolve(false), close() {} } })
  await b.send({ op: 'create', req: req('required') }); await b.send({ t: 'ok' })
  await b.send({ t: 'secret', password: 'pw' } as any) // the old message: now just "not ok"
  expect(b.out.at(-1)!.t).toBe('decline'); expect(asked).toBe(0); expect(stepUps).toBe(0); expect(d.calls.some((c) => c.fn === 'create')).toBe(false)
  const c = fakePort(); await runPasskey(pass, d.p, 'ext', c.port as any, clockAt(undefined), () => T0, () => { asked++; return { done: Promise.resolve(false), close() {} } })
  await c.send({ op: 'create', req: req('required') }); await c.send({ t: 'ok' }); await c.send({ t: 'cancel' })
  expect(c.out.at(-1)!.t).toBe('decline'); expect(asked).toBe(0)
  // no verifier at all (default): declines without a card
  const n = fakePort(); await runPasskey(pass, d.p, 'ext', n.port as any, clockAt(undefined), () => T0)
  await n.send({ op: 'create', req: req('required') }); await n.send({ t: 'ok' })
  expect(n.out.map((m) => m.t)).toEqual(['confirm', 'decline'])
})

test('UV: closing the verify window, a dropped verify port or three wrong tries decline the passkey', async () => {
  const x = await toVerify(withStepUp(withItems(fakePass())))
  await x.page.send({ t: 'hello', nonce: x.nonce })
  x.w.close(40); await tick()
  expect(x.a.out.at(-1)!.t).toBe('decline'); expect(x.d.calls.some((c) => c.fn === 'create')).toBe(false); expect(x.clock.v).not.toBe(T0)

  const y = await toVerify(withStepUp(withItems(fakePass())))
  await y.page.send({ t: 'hello', nonce: y.nonce })
  y.page.drop(); await tick()
  expect(y.a.out.at(-1)!.t).toBe('decline'); expect(y.w.removed).toEqual([40])

  const z = await toVerify(withStepUp(withItems(fakePass())))
  await z.page.send({ t: 'hello', nonce: z.nonce })
  for (const p of ['a', 'b', 'c']) await z.page.send({ t: 'secret', password: p })
  expect(z.page.out.map((m) => m.t)).toEqual(['ready', 'wrong', 'wrong'])
  expect(z.a.out.at(-1)!.t).toBe('decline'); expect(z.page.gone()).toBe(true); expect(z.w.removed).toEqual([40]); expect(z.clock.v).not.toBe(T0)
  await z.page.send({ t: 'secret', password: 'pw' }) // too late
  expect(z.clock.v).not.toBe(T0)
})

test('UV: only the extension page in the window opened for it, with the one-time nonce, may answer', async () => {
  const x = await toVerify(withStepUp(withItems(fakePass())))
  const url = x.w.made[0].url
  // a content script (same extension id, a web page URL), another extension, another window, a wrong nonce, the popup page
  const bad = [verifyPort('https://evil.example/' + url.slice(url.indexOf('#')), 40), verifyPort(url, 40, 'other'), verifyPort(url, 41), verifyPort(url, undefined),
    verifyPort(`${PAGE}#verify=AAAAAAAAAAAAAAAAAAAAAA`, 40), verifyPort(url.replace('vault.html', 'popup.html'), 40)]
  for (const b of bad) {
    x.v.onConnect(b.port as any)
    if (!b.gone()) { await b.send({ t: 'hello', nonce: b === bad[4] ? 'AAAAAAAAAAAAAAAAAAAAAA' : x.nonce }); await b.send({ t: 'secret', password: 'pw' }) }
    expect(b.gone()).toBe(true); expect(b.out).toEqual([])
  }
  expect(x.clock.v).not.toBe(T0); expect(x.a.out.at(-1)!.t).toBe('verify')
  const early = verifyPort(url, 40); x.v.onConnect(early.port as any)
  await early.send({ t: 'secret', password: 'pw' }) // before hello: dropped
  expect(early.gone()).toBe(true); expect(x.clock.v).not.toBe(T0)
  await x.page.send({ t: 'hello', nonce: x.nonce })
  const second = verifyPort(url, 40); x.v.onConnect(second.port as any); await second.send({ t: 'hello', nonce: x.nonce })
  expect(second.gone()).toBe(true) // the nonce is taken
  await x.page.send({ t: 'secret', password: 'pw' })
  expect(x.a.out.at(-1)!.t).toBe('cred')
})

test('UV: a lock while the window is open, or while the server checks, declines and stamps nothing; the site leaving closes the window', async () => {
  const p1 = withStepUp(withItems(fakePass()))
  const x = await toVerify(p1)
  await x.page.send({ t: 'hello', nonce: x.nonce })
  p1.fire(); await tick()
  expect(x.a.out.at(-1)!.t).toBe('decline'); expect(x.w.removed).toEqual([40])

  const p2 = withStepUp(withItems(fakePass()))
  let open!: () => void; p2.gate = new Promise<void>((r) => { open = r })
  const y = await toVerify(p2)
  await y.page.send({ t: 'hello', nonce: y.nonce })
  await y.page.send({ t: 'secret', password: 'pw' }) // the server is still checking
  y.clock.e++; open(); await tick()                 // a lock came in between (epoch moved)
  expect(y.clock.v).not.toBe(T0); expect(y.a.out.at(-1)!.t).toBe('decline'); expect(y.d.calls.some((c) => c.fn === 'create')).toBe(false)

  const z = await toVerify(withStepUp(withItems(fakePass())))
  z.a.gone(); await tick()
  expect(z.w.removed).toEqual([40])
})

test('UV: stale unlock and preferred/discouraged/absent proceeds with user_verified=false', async () => {
  for (const uv of ['preferred', 'discouraged', undefined]) {
    const d = providerDouble(), pass = withItems(fakePass())
    const a = fakePort(); await runPasskey(pass, d.p, 'ext', a.port as any, clockAt(T0 - UV_FRESH_MS - 1), () => T0)
    await a.send({ op: 'create', req: req(uv) }); await a.send({ t: 'ok' })
    expect(a.out.map((m) => m.t)).toEqual(['confirm', 'cred'])
    expect(d.calls.at(-1)).toMatchObject({ fn: 'create', uv: false })
    const id = (a.out[1] as any).cred.rawId
    const g = fakePort(); await runPasskey(pass, d.p, 'ext', g.port as any, clockAt(undefined), () => T0)
    await g.send({ op: 'get', req: { challenge: b64u(Uint8Array.of(5)), allowCredentials: [{ id }], userVerification: uv } })
    await g.send({ t: 'pick', id: (g.out[0] as any).options[0].id })
    expect(d.calls.at(-1)).toMatchObject({ fn: 'get', uv: false })
  }
})

// ---- (b) the stamp follows the Pass lock event, not a wrapper of pass.lock ----
function realPass() {
  const d: Record<string, any> = {}
  const env = { local: { get: async (k: string[]) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i: any) => void Object.assign(d, i), remove: async (k: string[]) => void k.forEach((x) => delete d[x]) },
    fetch: (async () => new Response('{}')) as any, makeSession: async () => ({}), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {} }
  const pass = new Pass(env as any) as any
  pass.unlock = async (p: string) => (p === 'f' ? 'second_factor' : 'signed_in')
  pass.unlockWithPin = async (p: string) => { if (p !== '1') throw new Error('x') }
  pass.resumeFromDesktop = async () => {} // the desktop-app handoff unlock
  return pass
}

test('trackUnlocks: successful unlocks mark the clock; second_factor and failed tries do not', async () => {
  const pass = realPass(), c = trackUnlocks(pass)
  expect(c.at()).toBeUndefined()
  await pass.unlock('f'); expect(c.at()).toBeUndefined()
  await expect(pass.unlockWithPin('9')).rejects.toThrow(); expect(c.at()).toBeUndefined()
  await pass.unlockWithPin('1'); expect(c.at()).toBeGreaterThan(0)
  await pass.lock(); expect(c.at()).toBeUndefined()
  await pass.unlock('ok'); expect(c.at()).toBeGreaterThan(0)
  await pass.signOut(); expect(c.at()).toBeUndefined()
})

test('trackUnlocks: a desktop-initiated lock (the raw lock bound before the clock) forgets the stamp, and a desktop handoff unlock never sets it', async () => {
  const pass = realPass()
  // background.ts order: createDesktopPair binds the unwrapped lock and replaces pass.lock, then listenPasskeys installs the clock.
  const rawLock = pass.lock.bind(pass)
  pass.lock = async () => { await rawLock() }
  const c = trackUnlocks(pass)
  await pass.unlockWithPin('1'); expect(c.at()).toBeGreaterThan(0)
  const e = c.epoch()
  await rawLock() // what a `lock` event from the desktop app and quietLock run
  expect(c.at()).toBeUndefined(); expect(c.epoch()).toBe(e + 1)
  await pass.resumeFromDesktop({}) // the app unlocks the extension again
  expect(c.at()).toBeUndefined()
  // with a fresh stamp too: handoff after a user unlock + desktop lock leaves nothing behind
  await pass.unlock('ok'); await rawLock(); await pass.resumeFromDesktop({})
  expect(c.at()).toBeUndefined()
})
