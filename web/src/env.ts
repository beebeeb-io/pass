// Web host adapter: Env for the Pass class. No chrome.*, no TS crypto; everything secret goes through wasm.
import type { Env, FetchDriver, SessionLike, TotpState, ImportPreview } from '../../extension/src/pass.ts'
import { autoLock, tabSync } from './lock.ts'
import { idbKV } from './store.ts'
import { wasm } from './wasm.ts'

/** `onLock` runs when the idle timer fires or another tab locks. */
export function webEnv(onLock: () => void = () => {}): Env {
  const timer = autoLock({ onLock })
  const tabs = tabSync({ onLock, onSignedOut: onLock })
  addEventListener('pointerdown', timer.activity)
  addEventListener('keydown', timer.activity)
  return {
    local: idbKV(),
    // The pass origin never sends or receives the api cookie.
    fetch: (u, i) => fetch(u, { ...i, credentials: 'omit' }),
    makeSession: async (driver: FetchDriver) => (await wasm()).PassSession.signedOut(driver) as unknown as SessionLike,
    scheduleLock: (m) => timer.schedule(m),
    cancelLock: () => timer.cancel(),
    writeClipboard: (t) => navigator.clipboard.writeText(t),
    sealMasterKey: async (phrase, password) => (await wasm()).PassSession.sealMasterKey(phrase, password),
    totpState: async (s, t) => (await wasm()).totpState(s, t) as TotpState,
    importPreview: async (f, d) => (await wasm()).importPreview(f, d) as ImportPreview,
    entropy: async (o) => (await wasm()).passwordEntropy(o.length, o.lower, o.upper, o.digits, o.symbols),
    generate: async (o) => (await wasm()).generatePassword(o.length, o.lower, o.upper, o.digits, o.symbols),
  }
}
