import { expect, test } from 'bun:test'
import { b64u, unb64u } from '../src/passkeys.ts'
import type { PasskeyCrypto } from '../src/passkeys.ts'
import { runPasskey, wasmPasskeyCrypto } from '../src/passkeys-bg.ts'
import type { PkIn, PkOut, PkStart } from '../src/passkeys-bg.ts'

// Same stand-in for the wasm exports as passkeys.test.ts; the contract is PasskeyCrypto.
const S = crypto.subtle
const dbl: PasskeyCrypto = {
  async generate() {
    const k = await S.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify'])
    const raw = new Uint8Array(await S.exportKey('raw', k.publicKey))
    return { pkcs8: Buffer.from(await S.exportKey('pkcs8', k.privateKey)).toString('base64'), x: raw.slice(1, 33), y: raw.slice(33) }
  },
  async sign(pkcs8, data) {
    const k = await S.importKey('pkcs8', new Uint8Array(Buffer.from(pkcs8, 'base64')), { name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign'])
    const raw = new Uint8Array(await S.sign({ name: 'ECDSA', hash: 'SHA-256' }, k, data as BufferSource))
    const int = (b: Uint8Array) => { let i = 0; while (i < 31 && !b[i]) i++; b = b.slice(i); if (b[0] & 0x80) b = Uint8Array.of(0, ...b); return Uint8Array.of(2, b.length, ...b) }
    const r = int(raw.slice(0, 32)), s = int(raw.slice(32))
    return Uint8Array.of(0x30, r.length + s.length, ...r, ...s)
  },
  async sha256(d) { return new Uint8Array(await S.digest('SHA-256', d as BufferSource)) },
  random: (n) => crypto.getRandomValues(new Uint8Array(n)),
}

// A Pass with just the vault/item calls the store uses.
function fakePass(state = 'unlocked') {
  const items: { id: string; item: any }[] = []
  return { items, state: async () => state, vaults: async () => [{ id: 'v1' }], items_: items,
    createItem: async (_v: string, item: unknown) => { items.push({ id: String(items.length), item }) } } as any
}
function fakePort(url = 'https://webauthn.test/login', frameId = 0, tabUrl = url) {
  const out: PkOut[] = []; let onMsg!: (m: PkStart | PkIn) => void
  const port = { name: 'bb-passkey', sender: { id: 'ext', frameId, url, tab: { url: tabUrl } }, onDisconnect: { addListener() {} },
    onMessage: { addListener: (f: typeof onMsg) => { onMsg = f } }, postMessage: (m: PkOut) => { out.push(m) }, disconnect() {} }
  const tick = () => new Promise((r) => setTimeout(r, 20))
  return { port, out, send: async (m: PkStart | PkIn) => { onMsg(m); await tick() } }
}
// Rebinds Pass.items(vaultId): rows of the fake.
const withItems = (p: any) => Object.assign(p, { items: async () => p.items_ })
const reqC = { challenge: b64u(Uint8Array.of(1)), rp: { id: 'webauthn.test', name: 'T' }, user: { id: b64u(Uint8Array.of(9)), name: 'ann' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] }

test('worker flow: confirm prompt, register, choose prompt, sign', async () => {
  const pass = withItems(fakePass())
  const a = fakePort(); await runPasskey(pass, dbl, 'ext', a.port as any)
  await a.send({ op: 'create', req: reqC })
  expect(a.out[0]).toEqual({ t: 'confirm', rp: 'webauthn.test', user: 'ann' })
  await a.send({ t: 'ok' })
  expect(a.out[1].t).toBe('cred')
  expect(pass.items_).toHaveLength(1)
  expect(pass.items_[0].item.type).toBe('passkey')
  const id = (a.out[1] as any).cred.rawId

  const b = fakePort(); await runPasskey(pass, dbl, 'ext', b.port as any)
  await b.send({ op: 'get', req: { challenge: b64u(Uint8Array.of(5)), allowCredentials: [{ id }] } })
  const ch = b.out[0] as Extract<PkOut, { t: 'choose' }>
  expect(ch.options).toEqual([{ id: pass.items_[0].item.passkeys[0].id, user: 'ann' }])
  await b.send({ t: 'pick', id: ch.options[0].id })
  const cred = (b.out[1] as any).cred
  expect(unb64u(cred.response.signature).length).toBeGreaterThan(60)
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
  const miss = fakePort(); await runPasskey(pass, wasmPasskeyCrypto(async () => ({})), 'ext', miss.port as any)
  await miss.send({ op: 'create', req: reqC })
  expect(miss.out).toHaveLength(1); expect(miss.out[0]).toMatchObject({ t: 'decline' })
})

test('no prompt and no work while the wasm lacks the passkey exports', async () => {
  const pass = withItems(fakePass())
  const p = fakePort(); await runPasskey(pass, wasmPasskeyCrypto(async () => ({})), 'ext', p.port as any)
  await p.send({ op: 'create', req: reqC })
  expect(p.out).toHaveLength(1); expect(p.out[0].t).toBe('decline')
  const g = fakePort(); await runPasskey(pass, wasmPasskeyCrypto(async () => ({ passkeyGenerate: () => null as any })), 'ext', g.port as any)
  await g.send({ op: 'get', req: { challenge: 'x' } }); expect(g.out.map((m) => m.t)).toEqual(['decline'])
  const ok = wasmPasskeyCrypto(async () => ({ passkeyGenerate: () => null as any, passkeySign: () => null as any, passkeySha256: () => null as any }))
  expect(await ok.ready!()).toBe(true)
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
