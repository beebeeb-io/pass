// The extension's host adapter: chrome.storage KV, alarms and the wasm loader. The only file besides web/src/wasm.ts that
// imports the wasm pkg. ui/ never sees chrome.* or the pkg.
import type { Env, FetchDriver, ImportPreview, KV, SessionLike, TotpState } from '../../ui/src/pass.ts'

export const LOCK_ALARM = 'bb-pass-autolock'
export const KEEPALIVE_ALARM = 'bb-pass-keepalive'

function chromeKV(area: chrome.storage.StorageArea): KV {
  return {
    get: (keys) => area.get(keys),
    set: (items) => area.set(items),
    remove: (keys) => area.remove(keys),
    keys: async () => Object.keys(await area.get(null)),
  }
}

async function wasmSession(driver: FetchDriver): Promise<SessionLike> {
  const mod = await wasmTools()
  return mod.PassSession.signedOut(driver) as unknown as SessionLike
}

let wasmReady: Promise<typeof import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')> | undefined
function wasmTools() {
  return (wasmReady ??= (async () => {
    const mod = await import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')
    await mod.default({ module_or_path: chrome.runtime.getURL('beebeeb_pass_wasm_bg.wasm') })
    return mod
  })())
}

export function chromeEnv(): Env {
  return {
    local: chromeKV(chrome.storage.local),
    fetch: (u, i) => fetch(u, i),
    makeSession: wasmSession,
    scheduleLock: (m) => {
      void chrome.alarms.create(LOCK_ALARM, { delayInMinutes: Math.max(m, 1) })
      void chrome.alarms.create(KEEPALIVE_ALARM, { periodInMinutes: 0.5 }) // keeps the worker (and the session) alive
    },
    cancelLock: () => {
      void chrome.alarms.clear(LOCK_ALARM)
      void chrome.alarms.clear(KEEPALIVE_ALARM)
    },
    writeClipboard: (t) => navigator.clipboard.writeText(t),
    sealMasterKey: async (phrase, password) => (await wasmTools()).PassSession.sealMasterKey(phrase, password),
    totpState: async (s, t) => (await wasmTools()).totpState(s, t) as TotpState,
    importPreview: async (f, d) => (await wasmTools()).importPreview(f, d) as ImportPreview,
    entropy: async (o) => (await wasmTools()).passwordEntropy(o.length, o.lower, o.upper, o.digits, o.symbols),
    generate: async (o) => (await wasmTools()).generatePassword(o.length, o.lower, o.upper, o.digits, o.symbols),
  }
}

