// The extension's host adapter: chrome.storage KV, alarms and the wasm loader. The only file besides web/src/wasm.ts that
// imports the wasm pkg. ui/ never sees chrome.* or the pkg.
import type { LiveEnv } from '../../ui/src/pass/live.ts'
import type { DesktopPairLike, Env, LiveEventInfo, FetchDriver, ImportFormatInfo, ImportPreview, KV, SessionLike, Tools, TotpState } from '../../ui/src/pass.ts'

export const LOCK_ALARM = 'bb-pass-autolock'
export const KEEPALIVE_ALARM = 'bb-pass-keepalive'

/** Same keys as web/src/store.ts: only these may reach chrome.storage.local, so a bare token or key
 *  cannot be stored by mistake. `pin`, `passkey`, `sealed` and `snapshot` hold sealed records; `desktop_pair` holds the raw
 *  pairing key (see security-model). */
export const SETTINGS = ['autoLockMin', 'theme', 'lang', 'clipSecs', 'askReveal', 'neverOffer', 'autofill', 'extLinkedShown', 'siteIcons', 'lockOnSleep', 'askMasterKey'] as const
const KEYS = new Set<string>(['email', 'device_id', 'sealed', 'session', 'pin', 'passkey', 'snapshot', 'revoke', 'desktop_pair', 'peers', 'ended', 'offer_snooze', 'send_items', 'inviteEmails', 'emergencyEmails', ...SETTINGS])
export function allowed(k: string): boolean {
  return KEYS.has(k)
}
/** Old plaintext `recent:<vault>` id lists: never written now, but sign-out still removes them (keep for one release). */
export const legacy = (k: string) => k.startsWith('recent:') && k.length > 7
function check(ks: string[], removing = false): void {
  for (const k of ks) if (!allowed(k) && !(removing && legacy(k))) throw new Error(`store: key not allowed: ${k}`)
}

// chrome.storage is JSON: bytes (the encrypted snapshot) travel as { __b64 }.
const B64 = '__b64'
function enc(v: unknown): unknown {
  if (v instanceof Uint8Array) {
    let s = ''
    for (let i = 0; i < v.length; i += 0x8000) s += String.fromCharCode(...v.subarray(i, i + 0x8000))
    return { [B64]: btoa(s) }
  }
  return v
}
function dec(v: any): any {
  return v && typeof v === 'object' && typeof v[B64] === 'string' ? Uint8Array.from(atob(v[B64]), (c) => c.charCodeAt(0)) : v
}

export function chromeKV(area: chrome.storage.StorageArea): KV {
  return {
    async get(keys) {
      check(keys)
      const r = await area.get(keys)
      return Object.fromEntries(Object.entries(r).map(([k, v]) => [k, dec(v)]))
    },
    set: async (items) => {
      check(Object.keys(items))
      await area.set(Object.fromEntries(Object.entries(items).map(([k, v]) => [k, enc(v)])))
    },
    remove: async (keys) => {
      check(keys, true)
      await area.remove(keys)
    },
    keys: async () => Object.keys(await area.get(null)).filter((k) => allowed(k) || legacy(k)), // legacy recent:* too, so a sign-out sweep finds them
  }
}

/** Sign-out removes `email` with the rest of its key list: that is the moment the live socket's token must go too. */
export function signOutClears(kv: KV, clear: () => void): KV {
  return { ...kv, remove: async (keys) => { if (keys.includes('email')) clear(); return kv.remove(keys) } }
}
let lastToken: string | undefined // the token the session's driver last sent; read by the live socket (service worker), never stored
async function wasmSession(driver: FetchDriver): Promise<SessionLike> {
  const mod = await wasmTools()
  return mod.PassSession.signedOut(((m: string, p: string, b?: string, t?: string, c?: unknown, h?: Record<string, string>) => { if (t) lastToken = t; return driver(m, p, b, t, c, h) }) as FetchDriver) as unknown as SessionLike
}

let wasmReady: Promise<typeof import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')> | undefined
function wasmTools() {
  return (wasmReady ??= (async () => {
    const mod = await import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')
    await mod.default({ module_or_path: chrome.runtime.getURL('beebeeb_pass_wasm_bg.wasm') })
    return mod
  })())
}

/** Free wasm tools, same set as web/src/env.ts: PIN rules (6 digits), generators, strength, import format detection. */
export const chromeTools: Tools = {
  generatePassphrase: async (w, s, c, n) => (await wasmTools()).generatePassphrase(w, s, c, n),
  generatePin: async (len) => (await wasmTools()).generatePin(len),
  sshKeygen: async (comment) => (await wasmTools()).sshKeygen(comment),
  sshInspect: async (pub, priv) => (await wasmTools()).sshInspect(pub, priv),
  importFormats: async () => (await wasmTools()).importFormats() as ImportFormatInfo[],
  guessImportFormat: async (name, first) => ((await wasmTools()).guessImportFormat(name, first) as string | undefined) ?? null,
  pinValid: async (pin) => (await wasmTools()).pinValid(pin),
  strength: async (pw) => (await wasmTools()).strength(pw) as { score: number; bits: number },
}

export function chromeEnv(): Env & LiveEnv {
  return {
    local: signOutClears(chromeKV(chrome.storage.local), () => { lastToken = undefined }),
    fetch: (u, i) => fetch(u, i),
    makeSession: wasmSession,
    live: {
      wasm: async () => { const w = await wasmTools(); return { parseLiveEvent: (t: string) => w.parseLiveEvent(t) as LiveEventInfo | null, liveBackoffMs: (n: number) => w.liveBackoffMs(n), liveUrl: (b: string) => w.liveUrl(b) } },
      token: () => lastToken,
    },
    tools: chromeTools,
    scheduleLock: (m) => {
      if (m > 0) void chrome.alarms.create(LOCK_ALARM, { delayInMinutes: Math.max(m, 0.5) })
      else void chrome.alarms.clear(LOCK_ALARM) // 0 = never: no lock alarm, but the keep-alive stays
      // Only while unlocked (cancelLock clears it). Firefox suspends an idle worker after 30 s, so it ticks faster there.
      const ff = typeof location !== 'undefined' && location.protocol === 'moz-extension:'
      void chrome.alarms.create(KEEPALIVE_ALARM, { periodInMinutes: ff ? 0.25 : 0.5 })
    },
    cancelLock: () => {
      void chrome.alarms.clear(LOCK_ALARM)
      void chrome.alarms.clear(KEEPALIVE_ALARM)
    },
    writeClipboard: (t) => navigator.clipboard.writeText(t),
    sealMasterKey: async (phrase, password) => (await wasmTools()).PassSession.sealMasterKey(phrase, password),
    totpState: async (s, t) => (await wasmTools()).totpState(s, t) as TotpState,
    importPreview: async (f, d) => (await wasmTools()).importPreview(f, d) as ImportPreview,
    entropy: async (o) => (await wasmTools()).passwordEntropy(o.length, o.lower, o.upper, o.digits, o.symbols, o.avoidAmbiguous),
    desktopPair: {
      create: async (email) => (await wasmTools()).DesktopPair.new(email) as unknown as DesktopPairLike,
      fromRecord: async (rec, email) => (await wasmTools()).DesktopPair.fromRecord(rec, email) as unknown as DesktopPairLike,
    },
    generate: async (o) => (await wasmTools()).generatePassword(o.length, o.lower, o.upper, o.digits, o.symbols, o.avoidAmbiguous),
  }
}

