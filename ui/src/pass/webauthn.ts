// The navigator.credentials adapter (page only: workers have no navigator). Options come from wasm (PRF input included).
import type { Webauthn } from './types.ts'

const b64url = (b: ArrayBuffer | Uint8Array): string => {
  const u = b instanceof Uint8Array ? b : new Uint8Array(b)
  let s = ''
  for (const x of u) s += String.fromCharCode(x)
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}
const prfOf = (c: PublicKeyCredential): Uint8Array | undefined => {
  const r = (c.getClientExtensionResults() as { prf?: { results?: { first?: ArrayBuffer } } }).prf?.results?.first
  return r ? new Uint8Array(r) : undefined
}
/** wasm hands `{auth_state, user_id, publicKey}` (or the bare options); the browser wants the options object, JSON form. */
const prfEnabledOf = (c: PublicKeyCredential): boolean | undefined => (c.getClientExtensionResults() as { prf?: { enabled?: boolean } }).prf?.enabled
const optionsOf = (json: string): Record<string, unknown> => {
  const o = JSON.parse(json) as Record<string, unknown>
  return (o.publicKey as Record<string, unknown> | undefined) ?? o
}
type WithParse = { parseRequestOptionsFromJSON(o: unknown): PublicKeyCredentialRequestOptions; parseCreationOptionsFromJSON(o: unknown): PublicKeyCredentialCreationOptions }

export const browserWebauthn: Webauthn = {
  async get(optionsJson, prfSalt) {
    const o = optionsOf(optionsJson)
    if (prfSalt) {
      const ext = (o.extensions ?? {}) as Record<string, unknown>
      o.extensions = { ...ext, prf: { eval: { first: b64url(prfSalt) } } }
    }
    const publicKey = (PublicKeyCredential as unknown as WithParse).parseRequestOptionsFromJSON(o)
    const cred = (await navigator.credentials.get({ publicKey })) as PublicKeyCredential | null
    if (!cred) throw new Error('passkey cancelled')
    return { assertionJson: JSON.stringify(cred.toJSON()), prf: prfOf(cred) }
  },
  async create(optionsJson) {
    const publicKey = (PublicKeyCredential as unknown as WithParse).parseCreationOptionsFromJSON(optionsOf(optionsJson))
    const cred = (await navigator.credentials.create({ publicKey })) as PublicKeyCredential | null
    if (!cred) throw new Error('passkey cancelled')
    return { attestationJson: JSON.stringify(cred.toJSON()), credentialId: cred.id, prf: prfOf(cred), prfEnabled: prfEnabledOf(cred) }
  },
}

