// The verify window (vault.html#verify=<nonce>): an extension-owned popup window, opened by the worker when a site
// requires user verification and the last unlock is stale. The account password is typed here, never in a page: it goes
// to the worker over this page's own port, the worker has the server check it, and the answer comes back on the port.
import { h, lockup } from '../../ui/src/app/dom.ts'
import { field } from '../../ui/src/app/ui.ts'
import type { VfIn, VfOut } from './passkeys-bg.ts'

const VERIFY_PORT = 'bb-verify' // = passkeys-bg.ts (not imported: keeps the worker code out of the page bundle)
interface PortLike { postMessage(m: VfIn): void; onMessage: { addListener(f: (m: VfOut) => void): void }; onDisconnect: { addListener(f: () => void): void } }

/** The nonce of a verify window URL, else undefined (the page is then the normal vault tab). */
export const verifyNonce = (hash: string): string | undefined => /^#verify=([\w-]{16,})$/.exec(hash)?.[1]

export function mountVerify(root: HTMLElement, nonce: string, connect = (): PortLike => chrome.runtime.connect({ name: VERIFY_PORT }), close = () => window.close()): void {
  document.title = 'Verify · Beebeeb Pass'
  const site = h('b', {})
  const pw = h('input', { type: 'password', autocomplete: 'current-password', placeholder: 'Account password', disabled: true })
  const fld = field({ label: 'Account password', icon: 'lock', input: pw })
  const go = h('button', { class: 'primary wide', type: 'submit', disabled: true }, 'Verify')
  const form = h('form', { class: 'auth-form' }, fld.el, go,
    h('button', { class: 'wide sm', type: 'button', onclick: () => close() }, 'Cancel'))
  const sub = h('p', { class: 'sub', role: 'status' }, h('span', { class: 'auth-spin' }), 'Waiting for Pass…')
  root.replaceChildren(h('main', { class: 'verify-main' }, h('div', { class: 'auth verify-auth' },
    lockup(), h('h1', {}, 'Confirm it is you'), sub, form)))
  const ready = (on: boolean) => { pw.disabled = !on; go.disabled = !on; if (on) pw.focus() }
  const port = connect()
  port.onDisconnect.addListener(() => close()) // unknown nonce, three wrong tries, a lock, or the site went away
  port.onMessage.addListener((m) => {
    if (m.t === 'ready') { site.textContent = m.rp; sub.replaceChildren('Signing in to ', site, ' with a passkey needs your account password.'); ready(true) }
    else if (m.t === 'wrong') {
      fld.setError(`That password was wrong. ${m.left} ${m.left === 1 ? 'try' : 'tries'} left.`)
      pw.value = ''; ready(true)
    } else if (m.t === 'ok') close()
  })
  form.addEventListener('submit', (e) => {
    e.preventDefault()
    if (!pw.value || pw.disabled) return
    const password = pw.value
    ready(false); fld.setError()
    port.postMessage({ t: 'secret', password })
  })
  port.postMessage({ t: 'hello', nonce })
}
