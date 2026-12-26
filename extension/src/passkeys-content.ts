// Passkey bridge + prompts, isolated-world side (called once from content.ts). Receives page asks from the MAIN-world hook
// over window.postMessage, runs them against the worker on one port, and shows the two prompts in the closed shadow UI:
// "Save a passkey?" and "Sign in with a passkey". Prompt buttons only react to trusted clicks (el() enforces it).
const PASSKEY_PORT = 'bb-passkey' // = passkeys-bg.ts (not imported: keeps the worker code out of the content bundle)
import type { PkIn, PkOut, PkStart } from './passkeys-bg.ts'
import type { CredentialJSON } from './passkeys.ts'
import { passkeysOff } from './passkeys-page.ts'

const BRIDGE = 'bb-pass-passkey'
export interface Kit {
  ui(): ShadowRoot
  el(tag: 'div' | 'button', cls?: string, text?: string, on?: (e: Event) => void): HTMLElement
  header(): HTMLElement
}

const FOOT = 'The passkey signs in on this device. Its private key never leaves your encrypted vault.'
type Card = { result: Promise<boolean>; close(): void }

/** One card: Pass mark + site host, title, rows, primary / secondary buttons, footnote. Styling is all in the shadow stylesheet (.pk). */
function card(k: Kit, site: string, title: string, rows: HTMLElement[], primary: [string, () => void], secondary: [string, () => void]): { close(): void } {
  const c = k.el('div', 'card pk'), hd = k.header()
  hd.append(k.el('div', 'site', site))
  const btns = k.el('div', 'row')
  btns.append(k.el('button', '', secondary[0], () => { c.remove(); secondary[1]() }), k.el('button', 'primary', primary[0], () => { c.remove(); primary[1]() }))
  c.append(hd, k.el('div', 'ttl', title), ...rows, btns, k.el('div', 'note', FOOT))
  k.ui().append(c)
  return { close: () => c.remove() }
}
const info = (k: Kit, label: string, value: string) => { const r = k.el('div', 'opt'); r.append(k.el('div', 'lbl', label), k.el('div', 't', value)); return r }

/** "Save a passkey?": rows user + vault. Resolves true on Save, false on "Use another way". */
export function showSave(k: Kit, m: { rp: string; user: string; vault: string }, say: (a: PkIn) => void): Card {
  let fin!: (v: boolean) => void
  const result = new Promise<boolean>((r) => { fin = r })
  const c = card(k, m.rp, 'Save a passkey?', [info(k, 'User', m.user || 'Passkey'), info(k, 'Vault', m.vault)],
    ['Save passkey', () => { say({ t: 'ok' }); fin(true) }], ['Use another way', () => { say({ t: 'cancel' }); fin(false) }])
  return { result, close: c.close }
}

/** "Sign in with a passkey": one row per option (item title + user), the first preselected. Resolves true on Continue. */
export function showChoose(k: Kit, m: { rp: string; options: { id: string; user: string; title: string }[] }, say: (a: PkIn) => void): Card {
  let fin!: (v: boolean) => void
  const result = new Promise<boolean>((r) => { fin = r })
  let sel = m.options[0]?.id
  const rows: HTMLElement[] = []
  const mark = () => m.options.forEach((o, i) => rows[i].setAttribute('aria-pressed', String(o.id === sel)))
  m.options.forEach((o) => {
    const r = k.el('button', 'opt', '', () => { sel = o.id; mark() }), tx = k.el('div', 'tx')
    tx.append(k.el('div', 't', o.title || o.user || 'Passkey'), k.el('div', 's', o.user))
    r.append(tx); rows.push(r)
  })
  mark()
  const c = card(k, m.rp, 'Sign in with a passkey', rows,
    ['Continue', () => { if (sel) say({ t: 'pick', id: sel }); else say({ t: 'cancel' }); fin(!!sel) }], ['Use another way', () => { say({ t: 'cancel' }); fin(false) }])
  return { result, close: c.close }
}

/** "Confirm it is you": the vault was unlocked too long ago and the site requires user verification. Nothing is typed here:
 *  the page can watch keys typed into anything a content script draws, so the button opens the extension's own window.
 *  Resolves true on "Verify in Beebeeb Pass" (the worker then answers with a credential or a decline). */
export function showVerify(k: Kit, m: { rp: string }, say: (a: PkIn) => void): Card {
  let fin!: (v: boolean) => void
  const result = new Promise<boolean>((r) => { fin = r })
  const c = card(k, m.rp, 'Confirm it is you', [info(k, 'Verify', 'This site needs you to confirm it is you. Beebeeb Pass asks for your account password in its own window.')],
    ['Verify in Beebeeb Pass', () => { say({ t: 'ok' }); fin(true) }], ['Use another way', () => { say({ t: 'cancel' }); fin(false) }])
  return { result, close: c.close }
}

export function startPasskeyBridge(k: Kit, port = (): chrome.runtime.Port => chrome.runtime.connect({ name: PASSKEY_PORT }), off = passkeysOff()): void {
  if (off) return // Firefox: passkeys are off, nothing listens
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
      const pr = m.t === 'confirm' ? showSave(k, m, say) : m.t === 'verify' ? showVerify(k, m, say) : showChoose(k, m, say)
      open = pr; void pr.result.then((ok) => { if (!ok) fin(null) })
    })
    const msg: PkStart = d.op === 'create' ? { op: 'create', req: d.req } : { op: 'get', req: d.req }
    p.postMessage(msg)
  })
}
