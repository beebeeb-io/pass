// Passkey bridge + prompts, isolated-world side (called once from content.ts). Receives page asks from the MAIN-world hook
// over window.postMessage, runs them against the worker on one port, and shows the two prompts in the closed shadow UI:
// "Save this passkey?" and "Choose a passkey". Prompt buttons only react to trusted clicks (el() enforces it).
const PASSKEY_PORT = 'bb-passkey' // = passkeys-bg.ts (not imported: keeps the worker code out of the content bundle)
import type { PkIn, PkOut, PkStart } from './passkeys-bg.ts'
import type { CredentialJSON } from './passkeys.ts'

const BRIDGE = 'bb-pass-passkey'
export interface Kit {
  ui(): ShadowRoot
  el(tag: 'div' | 'button', cls?: string, text?: string, on?: (e: Event) => void): HTMLElement
  header(): HTMLElement
}

/** Show one card; resolves when a button is clicked (or `null` if it is dismissed by the port closing). */
function prompt<T>(k: Kit, title: string, buttons: (done: (v: T) => void) => HTMLElement[], rows: HTMLElement[] = []): { result: Promise<T>; close(): void } {
  const card = k.el('div', 'card'); card.style.right = '16px'; card.style.top = '16px'
  card.append(k.header(), k.el('div', 'body', title), ...rows)
  let fin!: (v: T) => void
  const result = new Promise<T>((r) => { fin = r })
  const row = k.el('div', 'row'); row.append(...buttons((v) => { card.remove(); fin(v) }))
  card.append(row); k.ui().append(card)
  return { result, close: () => card.remove() }
}

export function startPasskeyBridge(k: Kit, port = (): chrome.runtime.Port => chrome.runtime.connect({ name: PASSKEY_PORT })): void {
  window.addEventListener('message', (e: MessageEvent) => {
    const d = e.data
    if (e.source !== window || !d || d.bridge !== BRIDGE || d.dir !== 'ask' || typeof d.id !== 'string' || (d.op !== 'create' && d.op !== 'get')) return
    const reply = (cred: CredentialJSON | null) => window.postMessage({ bridge: BRIDGE, dir: 'reply', id: d.id, cred }, window.location.origin)
    let p: chrome.runtime.Port
    try { p = port() } catch { return reply(null) }
    let open: { close(): void } | undefined
    let settled = false
    const fin = (c: CredentialJSON | null) => { if (settled) return; settled = true; open?.close(); reply(c); try { p.disconnect() } catch { /* closed */ } }
    p.onDisconnect.addListener(() => fin(null))
    p.onMessage.addListener((m: PkOut) => {
      open?.close()
      if (m.t === 'cred') return fin(m.cred)
      if (m.t === 'decline') return fin(null) // the page falls back to the platform
      const say = (a: PkIn) => p.postMessage(a)
      if (m.t === 'confirm') {
        const pr = prompt<boolean>(k, `Save a passkey for ${m.rp}${m.user ? ` (${m.user})` : ''} to Beebeeb Pass?`, (done) => [
          k.el('button', '', 'Use another way', () => { say({ t: 'cancel' }); done(false) }),
          k.el('button', 'primary', 'Save passkey', () => { say({ t: 'ok' }); done(true) })])
        open = pr; void pr.result.then((ok) => { if (!ok) fin(null) })
      } else {
        let pr!: ReturnType<typeof prompt<string | null>>
        pr = prompt<string | null>(k, `Choose a passkey for ${m.rp}`, (done) => [
          k.el('button', '', 'Use another way', () => { say({ t: 'cancel' }); done(null) })],
        m.options.map((o) => k.el('button', '', o.user || 'Passkey', () => { say({ t: 'pick', id: o.id }); pr.close(); })))
        open = pr; void pr.result.then((v) => { if (v === null) fin(null) })
      }
    })
    const msg: PkStart = d.op === 'create' ? { op: 'create', req: d.req } : { op: 'get', req: d.req }
    p.postMessage(msg)
  })
}
