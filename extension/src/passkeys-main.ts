// MAIN-world entry (manifest: content script with "world": "MAIN", run_at document_start). Installs the passkey hook and
// asks the isolated content script over window.postMessage. Holds no secrets; any page script can already see this channel,
// and the worker re-validates every request against the browser-reported tab URL.
import { installPasskeyHook, passkeysOff } from './passkeys-page.ts'
import type { Ask } from './passkeys-page.ts'

const BRIDGE = 'bb-pass-passkey'
let seq = 0
const ask: Ask = (op, req) => new Promise((resolve) => {
  const id = `${Date.now()}.${++seq}`
  const on = (e: MessageEvent) => {
    const d = e.data
    if (e.source !== window || !d || d.bridge !== BRIDGE || d.dir !== 'reply' || d.id !== id) return
    window.removeEventListener('message', on)
    resolve(d.cred ?? null)
  }
  window.addEventListener('message', on)
  window.postMessage({ bridge: BRIDGE, dir: 'ask', id, op, req }, window.location.origin)
})
if (!passkeysOff() && navigator.credentials && !(window as unknown as Record<string, unknown>).__bbPassHook) {
  ;(window as unknown as Record<string, unknown>).__bbPassHook = true
  installPasskeyHook(navigator, ask)
}
