// Web host adapter: Env for the Pass class. No chrome.*, no TS crypto; everything secret goes through wasm.
import { API_URL } from '../../ui/src/pass.ts'
import type { Env, FetchDriver, SessionLike, TotpState, ImportPreview, ImportFormatInfo, Item, Tools } from '../../ui/src/pass.ts'
import type { AccountWasm, SignUpLike } from '../../ui/src/pass/signup.ts'
import { autoLock, tabSync } from './lock.ts'
import { idbKV } from './store.ts'
import { wasm } from './wasm.ts'

export type WebEnv = Env & {
  account: AccountWasm
  revokeWithSecret(deviceId: string, secretB64: string): Promise<void>
  broadcast(msg: { t: 'signed-out' }): void
  /** Pushes the idle timer out (call on pointer / key activity). */
  activity(): void
  /** Cross-tab messages: lock, signed-out and unlocked. */
  tabs: ReturnType<typeof tabSync>
}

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
const optionsOf = (json: string): Record<string, unknown> => {
  const o = JSON.parse(json) as Record<string, unknown>
  return (o.publicKey as Record<string, unknown> | undefined) ?? o
}
type WithParse = { parseRequestOptionsFromJSON(o: unknown): PublicKeyCredentialRequestOptions; parseCreationOptionsFromJSON(o: unknown): PublicKeyCredentialCreationOptions }

const webauthn: NonNullable<Env['webauthn']> = {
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
    return { attestationJson: JSON.stringify(cred.toJSON()), credentialId: cred.id, prf: prfOf(cred) }
  },
}

const tools: Tools = {
  generatePassphrase: async (w, s, c, n) => (await wasm()).generatePassphrase(w, s, c, n),
  generatePin: async (len) => (await wasm()).generatePin(len),
  sshKeygen: async (comment) => (await wasm()).sshKeygen(comment),
  importFormats: async () => (await wasm()).importFormats() as ImportFormatInfo[],
  guessImportFormat: async (name, first) => ((await wasm()).guessImportFormat(name, first) as string | undefined) ?? null,
  pinValid: async (pin) => (await wasm()).pinValid(pin),
  strength: async (pw) => (await wasm()).strength(pw) as { score: number; bits: number },
}

/** `onLock` runs when the idle timer fires or another tab locks. */
export function webEnv(onLock: () => void = () => {}, onSignedOut: () => void = onLock, onUnlocked?: () => void): WebEnv {
  const timer = autoLock({ onLock })
  const tabs = tabSync({ onLock, onSignedOut, onUnlocked })
  const fetchOmit: Env['fetch'] = (u, i) => fetch(u, { ...i, credentials: 'omit' })
  // (method, path, body, token, contentType?, headers?). A contentType means a binary call: the body is a
  // Uint8Array and the answer comes back as `bytes`. `headers` are extra request headers (X-Confirm-Token).
  const driver = async (
    method: string,
    path: string,
    body?: string | Uint8Array,
    token?: string,
    contentType?: string,
    headers?: Record<string, string>,
  ): Promise<{ status: number; body: string; bytes?: Uint8Array }> => {
    const r = await fetchOmit(API_URL + path, {
      method,
      headers: {
        'content-type': contentType ?? 'application/json',
        'x-beebeeb-client': 'pass-web',
        ...(token ? { authorization: `Bearer ${token}` } : {}),
        ...(headers ?? {}),
      },
      body: body as BodyInit | undefined,
      cache: 'no-store',
    })
    if (contentType) return { status: r.status, body: '', bytes: new Uint8Array(await r.arrayBuffer()) }
    return { status: r.status, body: await r.text() }
  }
  return {
    clientName: 'pass-web',
    local: idbKV(),
    // The pass origin never sends or receives the api cookie.
    fetch: fetchOmit,
    // The core's own driver (`d`) is JSON-only: it drops binary bodies/answers and extra headers
    // (X-Confirm-Token). The session always runs on this env's full driver.
    makeSession: async (_d: FetchDriver) => (await wasm()).PassSession.signedOut(driver) as unknown as SessionLike,
    scheduleLock: (m) => timer.schedule(m), // 0 = never
    cancelLock: () => timer.cancel(),
    writeClipboard: (t) => navigator.clipboard.writeText(t),
    sealMasterKey: async (phrase, password) => (await wasm()).PassSession.sealMasterKey(phrase, password),
    totpState: async (s, t) => (await wasm()).totpState(s, t) as TotpState,
    importPreview: async (f, d, p?: string) => (await wasm()).importPreview(f, d, p) as ImportPreview,
    entropy: async (o) => (await wasm()).passwordEntropy(o.length, o.lower, o.upper, o.digits, o.symbols),
    generate: async (o) => (await wasm()).generatePassword(o.length, o.lower, o.upper, o.digits, o.symbols),
    tools,
    webauthn,
    // Sign-up and recovery run in core; the FetchDriver is the same one the session uses.
    account: {
      signUpStart: async (email, _f) => (await (await wasm()).signUpStart(email, driver)) as unknown as SignUpLike,
      recoverStart: async (email, phrase, _f) => (await wasm()).recoverStart(email, phrase, driver),
      recoverFinish: async (pw) => (await (await wasm()).recoverFinish(pw)) as unknown as SessionLike,
    },
    // Sign-out revokes this device with the secret kept in KV (base64), no session needed.
    revokeWithSecret: async (deviceId, secretB64) =>
      (await wasm()).revokeWithSecret(driver, deviceId, Uint8Array.from(atob(secretB64), (c) => c.charCodeAt(0))),
    broadcast: () => tabs.signedOut(),
    sendOpen: async (id, key, pw) => (await (await wasm()).sendOpen(driver, id, key, pw ?? null)) as Item,
    activity: timer.activity,
    tabs,
  }
}
