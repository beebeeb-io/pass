// Passkey provider, protocol side (runs in the service worker). The authenticator (keys, CBOR, COSE, flags, signing,
// rpId check) is the Pass crate, reached through `PasskeyProvider` (wasm). This file only moves JSON: it picks the
// passkey records, asks the crate, and hands the credential back. No crypto or authenticator bytes are made here.
import type { PasskeyRecord } from '../../ui/src/pass/types.ts'

/** The crate's provider (wasm `passkeyProviderCreate` / `passkeyProviderGet` / `passkeyRpIdAllowed`). */
export interface PasskeyProvider {
  /** False while the wasm lacks the three exports; the provider then declines before any prompt. */
  ready(): Promise<boolean>
  create(requestJson: string, origin: string, nowMs: number, userVerified: boolean): Promise<{ record: PasskeyRecord; credential: CredentialJSON }>
  get(record: PasskeyRecord, requestJson: string, origin: string, userVerified: boolean): Promise<CredentialJSON>
  rpIdAllowed(rpId: string, origin: string): Promise<boolean>
}
/** A passkey of the unlocked vault with the title of the item that holds it. */
export interface PasskeyMatch { rec: PasskeyRecord; title: string }
/** The passkey items of the unlocked vault; new ones go to the first vault the user can write. */
export interface PasskeyStore {
  find(rpId: string): Promise<PasskeyMatch[]>
  /** First vault with role owner/editor; undefined when there is none. */
  writable(): Promise<{ id: string; name: string } | undefined>
  save(vaultId: string, rec: PasskeyRecord, title: string): Promise<void>
}

export interface CreateRequest {
  challenge: string; rp: { id?: string; name?: string }; user: { id: string; name: string; displayName?: string }
  pubKeyCredParams: { type: string; alg: number }[]; excludeCredentials?: { id: string }[]
  /** The RP's `authenticatorSelection.userVerification`. */
  userVerification?: string
}
export interface GetRequest { challenge: string; rpId?: string; allowCredentials?: { id: string }[]; userVerification?: string }
/** Sent back to the page hook; the hook builds the PublicKeyCredential. */
export interface CredentialJSON {
  id: string; rawId: string; type: 'public-key'; authenticatorAttachment: 'platform'
  response: { clientDataJSON: string; attestationObject?: string; authenticatorData?: string; signature?: string; userHandle?: string; publicKey?: string; publicKeyAlgorithm?: number }
}

/** The vault counts as user-verified (password, PIN or passkey unlock) for this long. */
export const UV_FRESH_MS = 5 * 60_000
/** 'verified': unlocked recently, the UV flag is honest. 'ask': the RP requires UV and the unlock is stale, so ask for the
 *  password first. 'unverified': the RP does not require it, proceed with the flag off. */
export function uvPlan(userVerification: string | undefined, verifiedAt: number | undefined, now: number): 'verified' | 'ask' | 'unverified' {
  if (verifiedAt !== undefined && now - verifiedAt >= 0 && now - verifiedAt <= UV_FRESH_MS) return 'verified'
  return userVerification === 'required' ? 'ask' : 'unverified'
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

/** A page may only use an rpId that is its own host or a registrable parent of it; the crate decides. */
export async function rpIdAllowed(p: PasskeyProvider, rpId: string, origin: string): Promise<boolean> {
  try { return await p.rpIdAllowed(rpId, origin) } catch { return false }
}

const hostOf = (origin: string) => new URL(origin).hostname

/** Everything that can refuse a create before the user is asked: rpId, a writable vault, the exclude list. */
export async function precheckCreate(req: CreateRequest, origin: string, p: PasskeyProvider, store: PasskeyStore): Promise<{ rpId: string; vault: { id: string; name: string } }> {
  const rpId = req.rp.id ?? hostOf(origin)
  if (!(await rpIdAllowed(p, rpId, origin))) throw new PasskeyDecline('rp id does not match this site')
  const vault = await store.writable()
  if (!vault) throw new PasskeyDecline('no vault to save into')
  const existing = await store.find(rpId)
  if (req.excludeCredentials?.some((e) => existing.some((m) => m.rec.credential_id === e.id))) throw new PasskeyDecline('already registered')
  return { rpId, vault }
}

/** Register: the crate makes the key and the "none" attestation; the record goes to the vault. Declines what we cannot do. */
export async function createPasskey(req: CreateRequest, origin: string, p: PasskeyProvider, store: PasskeyStore, now = Date.now(), userVerified = false, into?: string): Promise<CredentialJSON> {
  const { rpId, vault } = await precheckCreate(req, origin, p, store)
  if (into && vault.id !== into) throw new PasskeyDecline('not the vault that was asked about')
  const { record, credential } = await p.create(JSON.stringify(req), origin, now, userVerified)
  await store.save(vault.id, record, req.rp.name || rpId)
  return credential
}

/** Sign in with the passkey the user picked (`pick` chooses when several match; declining throws). */
export async function getPasskey(req: GetRequest, origin: string, p: PasskeyProvider, store: PasskeyStore,
  pick: (matches: PasskeyMatch[]) => Promise<PasskeyRecord | undefined> = async (m) => m[0]?.rec,
  /** Asked after the user picked; may prompt for the password. */ userVerified: () => boolean | Promise<boolean> = () => false): Promise<CredentialJSON> {
  const rpId = req.rpId ?? hostOf(origin)
  if (!(await rpIdAllowed(p, rpId, origin))) throw new PasskeyDecline('rp id does not match this site')
  const allow = req.allowCredentials
  const matches = (await store.find(rpId)).filter((m) => !allow?.length || allow.some((a) => a.id === m.rec.credential_id))
  if (!matches.length) throw new PasskeyDecline('no passkey for this site')
  const rec = await pick(matches)
  if (!rec) throw new PasskeyDecline('declined')
  return p.get(rec, JSON.stringify(req), origin, await userVerified())
}
