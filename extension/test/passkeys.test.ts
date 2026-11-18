import { expect, test } from 'bun:test'
import type { PasskeyRecord } from '../../ui/src/pass/types.ts'
import { PasskeyDecline, b64u, createPasskey, getPasskey, rpIdAllowed, unb64u } from '../src/passkeys.ts'
import type { CreateRequest, PasskeyCrypto, PasskeyStore } from '../src/passkeys.ts'
import { installPasskeyHook } from '../src/passkeys-page.ts'

// Test double for the crate's wasm exports (WebCrypto, test only): same contract, so the flow can be verified end to end.
const S = crypto.subtle
const dbl: PasskeyCrypto = {
  async generate() {
    const k = await S.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify'])
    const raw = new Uint8Array(await S.exportKey('raw', k.publicKey))
    return { pkcs8: Buffer.from(await S.exportKey('pkcs8', k.privateKey)).toString('base64'), x: raw.slice(1, 33), y: raw.slice(33) }
  },
  async sign(pkcs8, data) {
    const k = await S.importKey('pkcs8', new Uint8Array(Buffer.from(pkcs8, 'base64')), { name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign'])
    const raw = new Uint8Array(await S.sign({ name: 'ECDSA', hash: 'SHA-256' }, k, data as BufferSource)) // P1363 r||s -> DER
    const int = (b: Uint8Array) => { let i = 0; while (i < 31 && !b[i]) i++; b = b.slice(i); if (b[0] & 0x80) b = Uint8Array.of(0, ...b); return Uint8Array.of(2, b.length, ...b) }
    const r = int(raw.slice(0, 32)), s = int(raw.slice(32))
    return Uint8Array.of(0x30, r.length + s.length, ...r, ...s)
  },
  async sha256(d) { return new Uint8Array(await S.digest('SHA-256', d as BufferSource)) },
  random: (n) => crypto.getRandomValues(new Uint8Array(n)),
}
const mem = (): PasskeyStore & { all: PasskeyRecord[] } => {
  const all: PasskeyRecord[] = []
  return { all, find: async (rp) => all.filter((r) => r.rp_id === rp), save: async (r) => { all.push(r) } }
}
// RP side of the fixture (what webauthn.io does): parse the attestation, verify the assertion signature.
function readCose(attObj: Uint8Array) {
  const i = attObj.length - 77 // authData tail = COSE key: a5 01 02 03 26 20 01 21 58 20 x 22 58 20 y (77 bytes)
  const k = attObj.slice(i)
  expect(k[0]).toBe(0xa5)
  return { x: k.slice(10, 42), y: k.slice(45, 77) }
}
const origin = 'https://webauthn.test'
const reqCreate: CreateRequest = { challenge: b64u(Uint8Array.of(1, 2, 3)), rp: { id: 'webauthn.test', name: 'T' }, user: { id: b64u(Uint8Array.of(9)), name: 'ann' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] }

test('fixture: register, then sign in, signature verifies against the registered key', async () => {
  const store = mem()
  const reg = await createPasskey(reqCreate, origin, dbl, store)
  expect(store.all).toHaveLength(1)
  expect(store.all[0].rp_id).toBe('webauthn.test')
  const { x, y } = readCose(unb64u(reg.response.attestationObject!))
  const pub = await S.importKey('jwk', { kty: 'EC', crv: 'P-256', x: b64u(x), y: b64u(y) }, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify'])
  const a = await getPasskey({ challenge: b64u(Uint8Array.of(7, 7)), allowCredentials: [{ id: reg.rawId }] }, origin, dbl, store)
  expect(a.response.userHandle).toBe(b64u(Uint8Array.of(9)))
  const cd = unb64u(a.response.clientDataJSON), ad = unb64u(a.response.authenticatorData!)
  expect(JSON.parse(new TextDecoder().decode(cd))).toMatchObject({ type: 'webauthn.get', origin, challenge: b64u(Uint8Array.of(7, 7)) })
  expect(b64u(ad.slice(0, 32))).toBe(b64u(await dbl.sha256(new TextEncoder().encode('webauthn.test'))))
  const der = unb64u(a.response.signature!) // DER -> r||s
  const rl = der[3], r = der.slice(4, 4 + rl), sl = der[5 + rl], s = der.slice(6 + rl, 6 + rl + sl)
  const fix = (b: Uint8Array) => { const o = new Uint8Array(32); o.set(b.length > 32 ? b.slice(b.length - 32) : b, 32 - Math.min(32, b.length)); return o }
  const p1363 = Uint8Array.of(...fix(r), ...fix(s))
  const signed = Uint8Array.of(...ad, ...(await dbl.sha256(cd)))
  expect(await S.verify({ name: 'ECDSA', hash: 'SHA-256' }, pub, p1363, signed)).toBe(true)
})

test('declines: foreign rp id, no ES256, duplicate, no passkey', async () => {
  const store = mem()
  expect(rpIdAllowed('evil.com', origin)).toBe(false)
  expect(rpIdAllowed('webauthn.test', 'https://login.webauthn.test')).toBe(true)
  expect(rpIdAllowed('test', 'https://webauthn.test')).toBe(false)
  expect(rpIdAllowed('co.uk', 'https://shop.co.uk')).toBe(false)
  expect(rpIdAllowed('co.uk', 'https://www.example.co.uk')).toBe(false)
  expect(rpIdAllowed('example.co.uk', 'https://www.example.co.uk')).toBe(true)
  expect(rpIdAllowed('localhost', 'http://localhost:3000')).toBe(true)
  expect(rpIdAllowed('example.com', 'http://example.com')).toBe(false)
  await expect(createPasskey({ ...reqCreate, rp: { id: 'evil.com' } }, origin, dbl, store)).rejects.toBeInstanceOf(PasskeyDecline)
  await expect(createPasskey({ ...reqCreate, pubKeyCredParams: [{ type: 'public-key', alg: -257 }] }, origin, dbl, store)).rejects.toBeInstanceOf(PasskeyDecline)
  await expect(getPasskey({ challenge: 'AA' }, origin, dbl, store)).rejects.toBeInstanceOf(PasskeyDecline)
  const reg = await createPasskey(reqCreate, origin, dbl, store)
  await expect(createPasskey({ ...reqCreate, excludeCredentials: [{ id: reg.id }] }, origin, dbl, store)).rejects.toBeInstanceOf(PasskeyDecline)
})

test('page hook: decline falls back to the platform, success returns a credential', async () => {
  const calls: string[] = []
  const nav = { credentials: { create: async () => (calls.push('platform-create'), null), get: async () => (calls.push('platform-get'), null) } } as unknown as { credentials: CredentialsContainer }
  const pk = { challenge: new Uint8Array([1]).buffer, rp: { id: 'x.test', name: 'x' }, user: { id: new Uint8Array([2]), name: 'u', displayName: 'u' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] }
  let reply: Awaited<ReturnType<typeof createPasskey>> | null = null
  installPasskeyHook(nav, async () => reply)
  await nav.credentials.create({ publicKey: pk as unknown as PublicKeyCredentialCreationOptions })
  await nav.credentials.get({ password: true } as CredentialRequestOptions)
  expect(calls).toEqual(['platform-create', 'platform-get'])
  reply = await createPasskey({ ...reqCreate, rp: { id: 'webauthn.test' } }, origin, dbl, mem())
  const cred = (await nav.credentials.create({ publicKey: pk as unknown as PublicKeyCredentialCreationOptions })) as PublicKeyCredential
  expect(cred.id).toBe(reply.id)
  expect((cred.response as AuthenticatorAttestationResponse).attestationObject.byteLength).toBeGreaterThan(70)
  expect(calls).toHaveLength(2)
})
