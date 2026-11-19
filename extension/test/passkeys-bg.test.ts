import { expect, test } from 'bun:test'
import { b64u } from '../src/passkeys.ts'
import { UV_FRESH_MS } from '../src/passkeys.ts'
import { runPasskey, trackUnlocks, wasmPasskeyProvider } from '../src/passkeys-bg.ts'
import type { PkIn, PkOut, PkStart } from '../src/passkeys-bg.ts'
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
  const out: PkOut[] = []; let onMsg!: (m: PkStart | PkIn) => void
  const port = { name: 'bb-passkey', sender: { id: 'ext', frameId, url, tab: { url: tabUrl } }, onDisconnect: { addListener() {} },
    onMessage: { addListener: (f: typeof onMsg) => { onMsg = f } }, postMessage: (m: PkOut) => { out.push(m) }, disconnect() {} }
  const tick = () => new Promise((r) => setTimeout(r, 20))
  return { port, out, send: async (m: PkStart | PkIn) => { onMsg(m); await tick() } }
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
const clockAt = (at?: number): UvClock & { v?: number } => { const c = { v: at, at: () => c.v, mark: (n = T0) => { c.v = n } }; return c }
const withStepUp = (pass: any, good = 'pw') => Object.assign(pass, { stepUp: async (p: string) => { if (p !== good) throw new Error('bad'); return 'tok' } })
const req = (userVerification?: string) => ({ ...reqC, userVerification })

test('UV: unlocked within 5 minutes signs with user_verified=true and asks nothing', async () => {
  const d = providerDouble(), pass = withItems(fakePass())
  const a = fakePort(); await runPasskey(pass, d.p, 'ext', a.port as any, clockAt(T0 - 60_000), () => T0)
  await a.send({ op: 'create', req: req('required') }); await a.send({ t: 'ok' })
  expect(a.out.map((m) => m.t)).toEqual(['confirm', 'cred'])
  expect(d.calls.at(-1)).toMatchObject({ fn: 'create', uv: true })
})

test('UV: stale unlock and userVerification=required asks for the master password first; wrong then right', async () => {
  const d = providerDouble(), pass = withStepUp(withItems(fakePass()))
  const a = fakePort(); const clock = clockAt(T0 - UV_FRESH_MS - 1)
  await runPasskey(pass, d.p, 'ext', a.port as any, clock, () => T0)
  await a.send({ op: 'create', req: req('required') }); await a.send({ t: 'ok' })
  expect(a.out.map((m) => m.t)).toEqual(['confirm', 'verify'])
  expect(d.calls.some((c) => c.fn === 'create')).toBe(false)
  await a.send({ t: 'secret', password: 'nope' })
  expect(a.out[2]).toEqual({ t: 'verify', rp: 'webauthn.test', wrong: true })
  await a.send({ t: 'secret', password: 'pw' })
  expect(a.out[3].t).toBe('cred'); expect(d.calls.at(-1)).toMatchObject({ fn: 'create', uv: true }); expect(clock.v).toBe(T0)
  // declining the card declines the request and signs nothing
  const b = fakePort(); await runPasskey(pass, d.p, 'ext', b.port as any, clockAt(undefined), () => T0)
  const n = d.calls.length
  await b.send({ op: 'create', req: req('required') }); await b.send({ t: 'ok' }); await b.send({ t: 'cancel' })
  expect(b.out.at(-1)!.t).toBe('decline'); expect(d.calls.length).toBe(n)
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

test('trackUnlocks: successful unlocks mark the clock, second_factor and lock do not keep it', async () => {
  const pass: any = { unlock: async (p: string) => (p === 'f' ? 'second_factor' : 'signed_in'), unlockWithPin: async (p: string) => { if (p !== '1') throw new Error('x') }, lock: async () => {}, signOut: async () => {} }
  const c = trackUnlocks(pass)
  expect(c.at()).toBeUndefined()
  await pass.unlock('f'); expect(c.at()).toBeUndefined()
  await expect(pass.unlockWithPin('9')).rejects.toThrow(); expect(c.at()).toBeUndefined()
  await pass.unlockWithPin('1'); expect(c.at()).toBeGreaterThan(0)
  await pass.lock(); expect(c.at()).toBeUndefined()
  await pass.unlock('ok'); expect(c.at()).toBeGreaterThan(0)
})
