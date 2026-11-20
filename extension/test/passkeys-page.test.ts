import { expect, test } from 'bun:test'
import { b64u } from '../src/passkeys.ts'
import type { CredentialJSON } from '../src/passkeys.ts'
import { installPasskeyHook, toCredential } from '../src/passkeys-page.ts'
import { showChoose, showSave, showVerify } from '../src/passkeys-content.ts'
import type { Kit } from '../src/passkeys-content.ts'

const bytes = (...n: number[]) => b64u(Uint8Array.from(n))
const buf = (...n: number[]) => Uint8Array.from(n).buffer
const reg: CredentialJSON = { id: bytes(1, 2), rawId: bytes(1, 2), type: 'public-key', authenticatorAttachment: 'platform',
  response: { clientDataJSON: bytes(3), attestationObject: bytes(4), authenticatorData: bytes(5), publicKey: bytes(6), publicKeyAlgorithm: -7 } }
const sig: CredentialJSON = { id: bytes(1, 2), rawId: bytes(1, 2), type: 'public-key', authenticatorAttachment: 'platform',
  response: { clientDataJSON: bytes(3), authenticatorData: bytes(5), signature: bytes(7), userHandle: bytes(9) } }

function hook(answer: CredentialJSON | null) {
  const calls: string[] = []; const asked: string[] = []
  const cc = { create: async () => { calls.push('platform-create'); return 'P' }, get: async (o: any) => { calls.push(`platform-get:${o?.mediation ?? ''}`); return 'P' } }
  installPasskeyHook({ credentials: cc as any }, async (op) => { asked.push(op); return answer })
  return { cc: cc as any, calls, asked }
}
const pk = { publicKey: { challenge: buf(1), rp: { id: 'a.test', name: 'A' }, user: { id: buf(2), name: 'n', displayName: 'N' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] } }
const gk = { publicKey: { challenge: buf(1), rpId: 'a.test' } }

test('conditional and silent get go straight to the browser, never to the extension', async () => {
  const h = hook(sig)
  expect(await h.cc.get({ ...gk, mediation: 'conditional' })).toBe('P')
  expect(await h.cc.get({ ...gk, mediation: 'silent' })).toBe('P')
  expect(h.asked).toEqual([])
  expect(h.calls).toEqual(['platform-get:conditional', 'platform-get:silent'])
})

test('aborted signals pass through', async () => {
  const h = hook(sig)
  const signal = AbortSignal.abort()
  await h.cc.get({ ...gk, signal }); await h.cc.create({ ...pk, signal })
  expect(h.asked).toEqual([])
})

test('decline (null from the extension) calls the platform', async () => {
  const h = hook(null)
  expect(await h.cc.create(pk)).toBe('P'); expect(await h.cc.get(gk)).toBe('P')
  expect(h.asked).toEqual(['create', 'get']); expect(h.calls).toEqual(['platform-create', 'platform-get:'])
})

test('registration credential: toJSON is the WebAuthn L3 shape, extension results are empty', async () => {
  const c: any = await hook(reg).cc.create(pk)
  expect(c.getClientExtensionResults()).toEqual({})
  expect(c.toJSON()).toEqual({ id: reg.id, rawId: reg.rawId, type: 'public-key', authenticatorAttachment: 'platform', clientExtensionResults: {},
    response: { clientDataJSON: bytes(3), authenticatorData: bytes(5), transports: ['internal', 'hybrid'], publicKey: bytes(6), publicKeyAlgorithm: -7, attestationObject: bytes(4) } })
  expect(new Uint8Array(c.response.getPublicKey())).toEqual(Uint8Array.of(6))
})

test('assertion credential: toJSON carries signature and userHandle', async () => {
  const c: any = toCredential(sig)
  expect(c.getClientExtensionResults()).toEqual({})
  expect(c.toJSON().response).toEqual({ clientDataJSON: bytes(3), authenticatorData: bytes(5), signature: bytes(7), userHandle: bytes(9) })
  const { userHandle: _u, ...noUh } = sig.response
  expect((toCredential({ ...sig, response: noUh }) as any).toJSON().response.userHandle).toBeUndefined()
})

// ---- prompts, against a tiny element double ----
interface N { tag: string; cls: string; text: string; kids: N[]; attrs: Record<string, string>; on?: () => void; removed: boolean
  append(...k: (N | string)[]): void; remove(): void; setAttribute(k: string, v: string): void }
function node(tag: string, cls = '', text = '', on?: () => void): N {
  const n: N = { tag, cls, text, kids: [], attrs: {}, on, removed: false,
    append(...k) { for (const x of k) n.kids.push(typeof x === 'string' ? node('#', '', x) : x) }, remove() { n.removed = true }, setAttribute(k, v) { n.attrs[k] = v } }
  return n
}
const all = (n: N): N[] => [n, ...n.kids.flatMap(all)]
function kit() {
  const root = node('root')
  const k: Kit = { ui: () => root as any, el: ((tag: string, cls?: string, text?: string, on?: () => void) => node(tag, cls, text, on)) as any, header: () => node("div", "hd") as any }
  const said: unknown[] = []
  return { k, root, said, say: (a: unknown) => said.push(a), find: (cls: string) => all(root).filter((n) => n.cls.split(' ').includes(cls)), text: () => all(root).map((n) => n.text).filter(Boolean) }
}

test('choose message: one row per option (title + user), Continue picks the selected one, no inline style', async () => {
  const t = kit()
  const c = showChoose(t.k, { rp: 'a.test', options: [{ id: 'x', user: 'ann', title: 'A login' }, { id: 'y', user: 'bob', title: 'B login' }] }, t.say)
  expect(t.text()).toEqual(expect.arrayContaining(['a.test', 'Sign in with a passkey', 'A login', 'ann', 'B login', 'bob', 'Continue', 'Use another way',
    'The passkey signs in on this device. Its private key never leaves your encrypted vault.']))
  const rows = t.find('opt')
  expect(rows.length).toBe(2); expect(rows[0].attrs['aria-pressed']).toBe('true')
  rows[1].on!(); expect(rows[1].attrs['aria-pressed']).toBe('true'); expect(rows[0].attrs['aria-pressed']).toBe('false')
  t.find('primary')[0].on!()
  expect(t.said).toEqual([{ t: 'pick', id: 'y' }]); expect(await c.result).toBe(true)
  expect(all(t.root).every((n) => !('style' in n))).toBe(true)
})

test('Cancel ("Use another way") posts {t:cancel} on both prompts', async () => {
  const a = kit()
  const c = showChoose(a.k, { rp: 'a.test', options: [{ id: 'x', user: 'ann', title: 't' }] }, a.say)
  a.find('row')[0].kids.find((n) => n.text === 'Use another way')!.on!()
  expect(a.said).toEqual([{ t: 'cancel' }]); expect(await c.result).toBe(false)
  const b = kit()
  const s = showSave(b.k, { rp: 'a.test', user: 'ann', vault: 'Mine' }, b.say)
  expect(b.text()).toEqual(expect.arrayContaining(['Save a passkey?', 'ann', 'Mine', 'Save passkey']))
  b.find('row')[0].kids.find((n) => n.text === 'Use another way')!.on!()
  expect(b.said).toEqual([{ t: 'cancel' }]); expect(await s.result).toBe(false)
})

test('Save passkey posts ok', async () => {
  const t = kit(); const s = showSave(t.k, { rp: 'a.test', user: '', vault: 'Mine' }, t.say)
  t.find('primary')[0].on!(); expect(t.said).toEqual([{ t: 'ok' }]); expect(await s.result).toBe(true)
})

test('verify card has no field: its button only says ok (the worker opens the extension window); cancel posts cancel', async () => {
  const t = kit(); const v = showVerify(t.k, { rp: 'a.test' }, t.say)
  expect(t.text()).toEqual(expect.arrayContaining(['a.test', 'Confirm it is you', 'Verify in Beebeeb Pass', 'Use another way']))
  expect(all(t.root).some((n) => n.tag === 'input')).toBe(false)
  t.find('primary')[0].on!(); expect(t.said).toEqual([{ t: 'ok' }]); expect(await v.result).toBe(true)
  const u = kit(); const w = showVerify(u.k, { rp: 'a.test' }, u.say)
  u.find('row')[0].kids.find((n) => n.text === 'Use another way')!.on!(); expect(u.said).toEqual([{ t: 'cancel' }]); expect(await w.result).toBe(false)
})

test('no password or PIN field in any page-injected UI: the only input the content script makes is the login search box', async () => {
  const src = (f: string) => Bun.file(new URL(`../src/${f}`, import.meta.url)).text()
  const made = (s: string) => [...s.matchAll(/createElement\(\s*['"`]input['"`]\s*\)|<input\b|el\(\s*['"`]input['"`]/g)].length
  const content = await src('content.ts')
  expect(made(await src('passkeys-content.ts'))).toBe(0)
  expect(made(await src('passkeys-main.ts'))).toBe(0)
  expect(made(content)).toBe(1)
  expect(content).toContain("search.type = 'search'")
  expect(/\.type\s*=\s*['"`](password|tel|number|text)['"`]/.test(content)).toBe(false)
  expect(/type=["']?password/.test(content)).toBe(false)
})
