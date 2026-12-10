// Passkey hook, page side. Must run in the page's own world (manifest: content script with "world": "MAIN"), because
// that is where navigator.credentials lives. It holds no secrets: it serialises the request, asks the extension through
// `ask`, and builds the PublicKeyCredential from the reply. When the extension declines (locked, no passkey, user
// chose the platform) it calls the browser's own implementation, so nothing is ever blocked.
import { b64u, unb64u } from './passkeys.ts'
import type { CreateRequest, CredentialJSON, GetRequest } from './passkeys.ts'

/** Passkeys are off on Firefox: the MAIN-world override and the verify window are not proven there, so the site's own WebAuthn runs untouched
 *  (no hook, no bridge, no listener). Checked in every layer, from the browser's own user agent. */
export const passkeysOff = (ua: string = typeof navigator === 'undefined' ? '' : navigator.userAgent): boolean => /\bFirefox\//.test(ua)

/** Resolves to a credential, or null for "use the platform". */
export type Ask = (op: 'create' | 'get', req: CreateRequest | GetRequest) => Promise<CredentialJSON | null>

const buf = (s: string) => unb64u(s).buffer as ArrayBuffer
const src = (b: BufferSource) => b64u(b instanceof ArrayBuffer ? new Uint8Array(b) : new Uint8Array(b.buffer, b.byteOffset, b.byteLength))

function toCreate(o: PublicKeyCredentialCreationOptions): CreateRequest {
  return { challenge: src(o.challenge), rp: { id: o.rp.id, name: o.rp.name }, user: { id: src(o.user.id), name: o.user.name, displayName: o.user.displayName },
    pubKeyCredParams: o.pubKeyCredParams.map((p) => ({ type: p.type, alg: p.alg })), excludeCredentials: o.excludeCredentials?.map((e) => ({ id: src(e.id) })), userVerification: o.authenticatorSelection?.userVerification }
}
function toGet(o: PublicKeyCredentialRequestOptions): GetRequest {
  return { challenge: src(o.challenge), rpId: o.rpId, allowCredentials: o.allowCredentials?.map((e) => ({ id: src(e.id) })), userVerification: o.userVerification }
}
export function toCredential(j: CredentialJSON): PublicKeyCredential {
  const r = j.response
  const response: Record<string, unknown> = { clientDataJSON: buf(r.clientDataJSON) }
  const json: Record<string, unknown> = { id: j.id, rawId: j.id, type: 'public-key', authenticatorAttachment: j.authenticatorAttachment, clientExtensionResults: {} }
  if (r.attestationObject) {
    Object.assign(response, { attestationObject: buf(r.attestationObject), getTransports: () => ['internal', 'hybrid'],
      getAuthenticatorData: () => buf(r.authenticatorData!), getPublicKey: () => buf(r.publicKey!), getPublicKeyAlgorithm: () => r.publicKeyAlgorithm,
      toJSON: () => ({ clientDataJSON: r.clientDataJSON, authenticatorData: r.authenticatorData, transports: ['internal', 'hybrid'], publicKey: r.publicKey,
        publicKeyAlgorithm: r.publicKeyAlgorithm, attestationObject: r.attestationObject }) })
  } else {
    Object.assign(response, { authenticatorData: buf(r.authenticatorData!), signature: buf(r.signature!), userHandle: r.userHandle ? buf(r.userHandle) : null,
      toJSON: () => ({ clientDataJSON: r.clientDataJSON, authenticatorData: r.authenticatorData, signature: r.signature, ...(r.userHandle ? { userHandle: r.userHandle } : {}) }) })
  }
  const cred = { id: j.id, rawId: buf(j.rawId), type: 'public-key', authenticatorAttachment: j.authenticatorAttachment, response,
    getClientExtensionResults: () => ({}), toJSON: () => ({ ...json, rawId: j.rawId, response: (response.toJSON as () => unknown)() }) }
  return cred as unknown as PublicKeyCredential
}

/** Replace create/get on `nav.credentials`. Only `publicKey` requests are ours; everything else passes straight through, and so do `silent` and `conditional` mediation (the browser's own autofill owns those). */
export function installPasskeyHook(nav: { credentials: CredentialsContainer }, ask: Ask): void {
  const cc = nav.credentials, create = cc.create.bind(cc), get = cc.get.bind(cc)
  const run = async <T>(op: 'create' | 'get', req: CreateRequest | GetRequest, fallback: () => Promise<T>): Promise<T> => {
    let c: CredentialJSON | null = null
    try { c = await ask(op, req) } catch { c = null }
    return c ? (toCredential(c) as unknown as T) : fallback()
  }
  cc.create = (o?: CredentialCreationOptions) => {
    const med = (o as { mediation?: string } | undefined)?.mediation // not in lib.dom's create() options yet
    if (!o?.publicKey || med === 'silent' || med === 'conditional' || o.signal?.aborted) return create(o)
    return run('create', toCreate(o.publicKey), () => create(o)) as Promise<Credential | null>
  }
  cc.get = (o?: CredentialRequestOptions) => {
    if (!o?.publicKey || o.mediation === 'silent' || o.mediation === 'conditional' || o.signal?.aborted) return get(o)
    return run('get', toGet(o.publicKey), () => get(o)) as Promise<Credential | null>
  }
}
