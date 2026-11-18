// Passkey provider, protocol side (runs in the service worker). Turns WebAuthn create/get requests (JSON, binary as
// base64url) into attestation / assertion responses. No key material is handled here: key generation, signing and
// hashing go through `PasskeyCrypto`, which the Pass crate fills via wasm. The private key lives only in the passkey
// item (PasskeyRecord.key, PKCS#8 base64), which the vault encrypts.
import type { PasskeyRecord } from '../../ui/src/pass/types.ts'

/** What the crate must provide (wasm). Signatures are ASN.1 DER ES256, as WebAuthn wants. */
export interface PasskeyCrypto {
  /** False while the crate lacks the passkey exports; the provider then declines before any prompt. Absent = ready. */
  ready?(): Promise<boolean>
  generate(): Promise<{ pkcs8: string; x: Uint8Array; y: Uint8Array }>
  sign(pkcs8: string, data: Uint8Array): Promise<Uint8Array>
  sha256(data: Uint8Array): Promise<Uint8Array>
  random(n: number): Uint8Array
}
/** The passkey items of the unlocked vault. */
export interface PasskeyStore {
  find(rpId: string): Promise<PasskeyRecord[]>
  save(rec: PasskeyRecord, title: string): Promise<void>
}

export interface CreateRequest {
  challenge: string; rp: { id?: string; name?: string }; user: { id: string; name: string; displayName?: string }
  pubKeyCredParams: { type: string; alg: number }[]; excludeCredentials?: { id: string }[]
}
export interface GetRequest { challenge: string; rpId?: string; allowCredentials?: { id: string }[] }
/** Sent back to the page hook; the hook builds the PublicKeyCredential. */
export interface CredentialJSON {
  id: string; rawId: string; type: 'public-key'; authenticatorAttachment: 'platform'
  response: { clientDataJSON: string; attestationObject?: string; authenticatorData?: string; signature?: string; userHandle?: string; publicKey?: string; publicKeyAlgorithm?: number }
}

export class PasskeyDecline extends Error { constructor(why: string) { super(why) } }

export const b64u = (b: Uint8Array): string => {
  let s = ''
  for (const c of b) s += String.fromCharCode(c)
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}
export const unb64u = (s: string): Uint8Array => {
  const p = s.replace(/-/g, '+').replace(/_/g, '/'), bin = atob(p + '='.repeat((4 - (p.length % 4)) % 4))
  return Uint8Array.from(bin, (c) => c.charCodeAt(0))
}
const utf8 = (s: string) => new TextEncoder().encode(s)
const cat = (...p: Uint8Array[]) => { const o = new Uint8Array(p.reduce((n, x) => n + x.length, 0)); let i = 0; for (const x of p) { o.set(x, i); i += x.length } return o }

/** Small built-in list of common public suffixes (no PSL dependency): a site must not claim one as its rpId. */
const PUBLIC_SUFFIXES = new Set(['com', 'net', 'org', 'edu', 'gov', 'io', 'app', 'dev', 'nl', 'de', 'fr', 'uk', 'eu', 'us', 'ca', 'au', 'jp', 'cn', 'in', 'br', 'ru',
  'co.uk', 'org.uk', 'ac.uk', 'gov.uk', 'me.uk', 'com.au', 'net.au', 'org.au', 'co.jp', 'or.jp', 'ne.jp', 'co.nz', 'co.za', 'co.in', 'com.br', 'com.cn', 'com.mx', 'com.tr',
  'github.io', 'gitlab.io', 'herokuapp.com', 'vercel.app', 'netlify.app', 'pages.dev', 'workers.dev', 'web.app', 'firebaseapp.com', 'blogspot.com', 'azurewebsites.net',
  'cloudfront.net', 'amazonaws.com', 's3.amazonaws.com', 'appspot.com'])

/** A page may only use an rpId that is its own host or a registrable-looking parent of it (WebAuthn §5.1.3). */
export function rpIdAllowed(rpId: string, origin: string): boolean {
  const u = new URL(origin)
  if (u.protocol !== 'https:' && !(u.protocol === 'http:' && (u.hostname === 'localhost' || u.hostname === '127.0.0.1'))) return false
  const h = u.hostname
  if (rpId === h) return !PUBLIC_SUFFIXES.has(rpId) || h === 'localhost'
  return h.endsWith(`.${rpId}`) && rpId.includes('.') && !/^[\d.]+$/.test(rpId) && !PUBLIC_SUFFIXES.has(rpId)
}

// ---- minimal CBOR (map, bytes, text, ints) for the none attestation and the COSE key ----
type C = number | string | Uint8Array | Map<number | string, C>
function head(major: number, n: number): Uint8Array {
  const m = major << 5
  if (n < 24) return Uint8Array.of(m | n)
  if (n < 256) return Uint8Array.of(m | 24, n)
  return Uint8Array.of(m | 25, n >> 8, n & 255)
}
export function cbor(v: C): Uint8Array {
  if (typeof v === 'number') return v >= 0 ? head(0, v) : head(1, -1 - v)
  if (typeof v === 'string') { const b = utf8(v); return cat(head(3, b.length), b) }
  if (v instanceof Uint8Array) return cat(head(2, v.length), v)
  return cat(head(5, v.size), ...[...v].flatMap(([k, x]) => [cbor(k), cbor(x)]))
}
const cose = (x: Uint8Array, y: Uint8Array) => cbor(new Map<number, C>([[1, 2], [3, -7], [-1, 1], [-2, x], [-3, y]]))

// BE + BS: Pass passkeys sync across devices, so they are backup-eligible and backed up.
const UP = 0x01, UV = 0x04, BE = 0x08, BS = 0x10, AT = 0x40
const flags = (extra = 0) => UP | UV | BE | BS | extra
const SPKI_ES256 = Uint8Array.from([0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00])

function clientData(type: 'webauthn.create' | 'webauthn.get', challenge: string, origin: string): Uint8Array {
  return utf8(JSON.stringify({ type, challenge, origin, crossOrigin: false }))
}

/** Register: new key in the crate, passkey record to the vault, "none" attestation back. Declines what we cannot do. */
export async function createPasskey(req: CreateRequest, origin: string, c: PasskeyCrypto, store: PasskeyStore, now = Date.now()): Promise<CredentialJSON> {
  const rpId = req.rp.id ?? new URL(origin).hostname
  if (!rpIdAllowed(rpId, origin)) throw new PasskeyDecline('rp id does not match this site')
  if (!req.pubKeyCredParams.some((p) => p.type === 'public-key' && p.alg === -7)) throw new PasskeyDecline('only ES256 is supported')
  const existing = await store.find(rpId)
  if (req.excludeCredentials?.some((e) => existing.some((r) => r.credential_id === e.id))) throw new PasskeyDecline('already registered')
  const k = await c.generate()
  const credId = c.random(32)
  const rec: PasskeyRecord = { id: b64u(c.random(16)), rp_id: rpId, user_name: req.user.name, user_handle: req.user.id, credential_id: b64u(credId), key: k.pkcs8, alg: -7, created: now }
  const key = cose(k.x, k.y)
  const authData = cat(await c.sha256(utf8(rpId)), Uint8Array.of(flags(AT), 0, 0, 0, 0), new Uint8Array(16), Uint8Array.of(0, credId.length), credId, key)
  const attestationObject = cbor(new Map<string, C>([['fmt', 'none'], ['attStmt', new Map()], ['authData', authData]]))
  await store.save(rec, `${rpId} passkey`)
  return { id: rec.credential_id, rawId: rec.credential_id, type: 'public-key', authenticatorAttachment: 'platform',
    response: { clientDataJSON: b64u(clientData('webauthn.create', req.challenge, origin)), attestationObject: b64u(attestationObject),
      authenticatorData: b64u(authData), publicKey: b64u(cat(SPKI_ES256, Uint8Array.of(4), k.x, k.y)), publicKeyAlgorithm: -7 } }
}

/** Sign in with the passkey the user picked (`pick` chooses when several match; declining throws). */
export async function getPasskey(req: GetRequest, origin: string, c: PasskeyCrypto, store: PasskeyStore,
  pick: (matches: PasskeyRecord[]) => Promise<PasskeyRecord | undefined> = async (m) => m[0]): Promise<CredentialJSON> {
  const rpId = req.rpId ?? new URL(origin).hostname
  if (!rpIdAllowed(rpId, origin)) throw new PasskeyDecline('rp id does not match this site')
  const all = await store.find(rpId)
  const allow = req.allowCredentials
  const matches = all.filter((r) => !allow?.length || allow.some((a) => a.id === r.credential_id))
  if (!matches.length) throw new PasskeyDecline('no passkey for this site')
  const rec = await pick(matches)
  if (!rec) throw new PasskeyDecline('declined')
  const authData = cat(await c.sha256(utf8(rpId)), Uint8Array.of(flags(), 0, 0, 0, 0))
  const cd = clientData('webauthn.get', req.challenge, origin)
  const sig = await c.sign(rec.key, cat(authData, await c.sha256(cd)))
  return { id: rec.credential_id, rawId: rec.credential_id, type: 'public-key', authenticatorAttachment: 'platform',
    response: { clientDataJSON: b64u(cd), authenticatorData: b64u(authData), signature: b64u(sig), userHandle: rec.user_handle } }
}
