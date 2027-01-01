// Web host adapter: Env for the Pass class. No chrome.*, no TS crypto; everything secret goes through wasm.
import { API_URL } from '../../ui/src/pass.ts'
import type { Env, FetchDriver, KV, SessionLike, TotpState, ImportPreview, ImportFormatInfo, ImportSource, Item, Tools } from '../../ui/src/pass.ts'
import type { AccountWasm, SignUpLike } from '../../ui/src/pass/signup.ts'
import { noteRefusal } from '../../ui/src/rate-limit.ts'
import { noteServerTime } from '../../ui/src/pass/server-time.ts'
import { browserWebauthn } from '../../ui/src/pass/webauthn.ts'
import { requestStops } from '../../ui/src/pass/core.ts'
import { signFor } from '../../ui/src/pass/plan-state.ts'
import { autoLock, tabSync } from './lock.ts'
import { idbKV } from './store.ts'
import { wasm } from './wasm.ts'
import type { LiveEnv } from '../../ui/src/pass/live.ts'
import type { LiveEventInfo } from '../../ui/src/pass.ts'

export type WebEnv = Env & LiveEnv & {
  account: AccountWasm
  revokeWithSecret(deviceId: string, secretB64: string): Promise<void>
  broadcast(msg: { t: 'signed-out' }): void
  /** Pushes the idle timer out (call on pointer / key activity). */
  activity(): void
  /** Cross-tab messages: lock, signed-out, unlocked, and whether an item is being typed. */
  tabs: ReturnType<typeof tabSync>
}

const b64url = (b: ArrayBuffer | Uint8Array): string => {
  const u = b instanceof Uint8Array ? b : new Uint8Array(b)
  let s = ''
  for (const x of u) s += String.fromCharCode(x)
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}
const tools: Tools = {
  generatePassphrase: async (w, s, c, n) => (await wasm()).generatePassphrase(w, s, c, n),
  generatePin: async (len) => (await wasm()).generatePin(len),
  sshKeygen: async (comment) => (await wasm()).sshKeygen(comment),
  sshInspect: async (pub, priv) => (await wasm()).sshInspect(pub, priv),
  importFormats: async () => (await wasm()).importFormats() as ImportFormatInfo[],
  importSources: async () => (await wasm()).importSources() as ImportSource[],
  guessImportFormat: async (name, first) => ((await wasm()).guessImportFormat(name, first) as string | undefined) ?? null,
  pinValid: async (pin) => (await wasm()).pinValid(pin),
  strength: async (pw) => (await wasm()).strength(pw) as { score: number; bits: number },
}

/** `onLock` runs when the idle timer fires or another tab locks. */
/** Sign-out removes `email` with the rest of its key list: that is the moment the live socket's token must go too. */
export function signOutClears(kv: KV, clear: () => void): KV {
  return { ...kv, remove: async (keys) => { if (keys.includes('email')) clear(); return kv.remove(keys) } }
}
export function webEnv(onLock: () => void = () => {}, onSignedOut: () => void = onLock, onUnlocked?: () => void, isTyping?: () => boolean): WebEnv {
  const timer = autoLock({ onLock })
  const tabs = tabSync({ onLock, onSignedOut, onUnlocked, isTyping })
  const fetchOmit: Env['fetch'] = (u, i) => fetch(u, { ...i, credentials: 'omit' })
  // (method, path, body, token, contentType?, headers?). A contentType means a binary call: the body is a
  // Uint8Array and the answer comes back as `bytes`. `headers` are extra request headers (X-Confirm-Token).
  let lastToken: string | undefined // the token the session's driver last sent; read by the live socket, never stored
  const stops = requestStops()
  const request = async (
    signal: AbortSignal | undefined,
    method: string,
    path: string,
    body?: string | Uint8Array,
    token?: string,
    contentType?: string,
    headers?: Record<string, string>,
  ): Promise<{ status: number; body: string; bytes?: Uint8Array }> => {
    if (token) lastToken = token
    const held = env.passHooks?.before(method, path)
    if (held) return held
    let r: Response
    try {
      r = await fetchOmit(API_URL + path, {
        method,
        headers: {
          'content-type': contentType ?? 'application/json',
          'x-beebeeb-client': 'pass-web',
          ...signFor(path),
          ...(token ? { authorization: `Bearer ${token}` } : {}),
          ...(headers ?? {}),
        },
        body: body as BodyInit | undefined,
        cache: 'no-store',
        signal,
      })
    } catch (e) {
      env.passHooks?.after(method, path, 0, '')
      throw e
    }
    noteServerTime(r)
    if (contentType) {
      const bytes = new Uint8Array(await r.arrayBuffer())
      const text = r.status >= 400 ? new TextDecoder().decode(bytes) : ''
      noteRefusal(r.status, text)
      env.passHooks?.after(method, path, r.status, text)
      return { status: r.status, body: '', bytes }
    }
    const text = await r.text()
    noteRefusal(r.status, text)
    env.passHooks?.after(method, path, r.status, text)
    return { status: r.status, body: text }
  }
  /** One per session (requestStops), so a drop stops only what that session asked. */
  const driverOf = () => {
    const ask = stops.session()
    return (method: string, path: string, body?: string | Uint8Array, token?: string, contentType?: string, headers?: Record<string, string>) =>
      ask(path, token, (signal) => request(signal, method, path, body, token, contentType, headers), method)
  }
  const env: WebEnv = {
    clientName: 'pass-web',
    live: {
      wasm: async () => { const w = await wasm(); return { parseLiveEvent: (t) => w.parseLiveEvent(t) as LiveEventInfo | null, liveBackoffMs: (n) => w.liveBackoffMs(n), liveUrl: (b) => w.liveUrl(b) } },
      token: () => lastToken,
    },
    local: signOutClears(idbKV(), () => { lastToken = undefined }),
    // The pass origin never sends or receives the api cookie.
    fetch: fetchOmit,
    // The core's own driver (`d`) is JSON-only: it drops binary bodies/answers and extra headers
    // (X-Confirm-Token). The session always runs on this env's full driver.
    makeSession: async (_d: FetchDriver) => (await wasm()).PassSession.signedOut(driverOf()) as unknown as SessionLike,
    abortRequests: () => stops.stop(),
    scheduleLock: (m) => timer.schedule(m), // 0 = never
    cancelLock: () => timer.cancel(),
    writeClipboard: (t) => navigator.clipboard.writeText(t),
    sealMasterKey: async (phrase, password) => (await wasm()).PassSession.sealMasterKey(phrase, password),
    totpState: async (s, t) => (await wasm()).totpState(s, t) as TotpState,
    importPreview: async (f, d, p?: string) => (await wasm()).importPreview(f, d, p) as ImportPreview,
    entropy: async (o) => (await wasm()).passwordEntropy(o.length, o.lower, o.upper, o.digits, o.symbols, o.avoidAmbiguous),
    generate: async (o) => (await wasm()).generatePassword(o.length, o.lower, o.upper, o.digits, o.symbols, o.avoidAmbiguous),
    tools,
    webauthn: browserWebauthn,
    // Sign-up and recovery run in core; the FetchDriver is the same one the session uses.
    account: {
      signUpStart: async (email, _f) => (await (await wasm()).signUpStart(email, driverOf())) as unknown as SignUpLike,
      recoverStart: async (email, phrase, _f) => (await wasm()).recoverStart(email, phrase, driverOf()),
      recoverFinish: async (pw) => (await (await wasm()).recoverFinish(pw)) as unknown as SessionLike,
      recoverForget: async () => (await wasm()).recoverForget(),
    },
    // Sign-out revokes this device with the secret kept in KV (base64), no session needed.
    revokeWithSecret: async (deviceId, secretB64) =>
      (await wasm()).revokeWithSecret(driverOf(), deviceId, Uint8Array.from(atob(secretB64), (c) => c.charCodeAt(0))),
    broadcast: () => tabs.signedOut(),
    sendOpen: async (id, key, pw) => (await (await wasm()).sendOpen(driverOf(), id, key, pw ?? null)) as Item,
    activity: timer.activity,
    tabs,
  }
  return env
}
