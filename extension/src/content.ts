// Content script (top frame only): detects login / sign-up fields, shows the inline Beebeeb Pass menu, fills on a
// user click, and offers to save or update after a submit. The page never sees vault data: the menu lives in a
// closed shadow root, and the background only returns a secret for the site of the tab that asked.
import { classify, formKind } from './detect.ts'
import type { FieldInfo, Role } from './detect.ts'
import type { Msg, Reply } from './messages.ts'

const send = (m: Msg): Promise<Reply> =>
  new Promise((res) => {
    try { chrome.runtime.sendMessage(m, (r: Reply | undefined) => res(chrome.runtime.lastError || !r ? { ok: false, error: 'unavailable' } : r)) }
    catch { res({ ok: false, error: 'unavailable' }) }
  })

function info(el: HTMLInputElement): FieldInfo {
  const lbl = el.labels?.[0]?.textContent ?? ''
  return { type: (el.type || 'text').toLowerCase(), name: el.name, id: el.id, autocomplete: el.autocomplete,
    placeholder: el.placeholder, label: `${el.getAttribute('aria-label') ?? ''} ${lbl}`.trim(), maxLength: el.maxLength }
}
const visible = (el: HTMLElement) => { const r = el.getBoundingClientRect(); return r.width > 4 && r.height > 4 && getComputedStyle(el).visibility !== 'hidden' }
const roleOf = (el: Element): Role => (el instanceof HTMLInputElement && !el.disabled && !el.readOnly && visible(el) ? classify(info(el)) : null)
const scopeOf = (el: HTMLElement): ParentNode => el.closest('form') ?? document
const inputsIn = (scope: ParentNode) => [...scope.querySelectorAll('input')] as HTMLInputElement[]

function setValue(el: HTMLInputElement, v: string) {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
  set.call(el, v)
  el.dispatchEvent(new Event('input', { bubbles: true }))
  el.dispatchEvent(new Event('change', { bubbles: true }))
}

// ---- shadow UI (board style: paper / ink / amber, Inter, one amber primary) ----
const CSS = `
:host{all:initial}
*{box-sizing:border-box;font:13px/1.4 Inter,ui-sans-serif,system-ui,sans-serif}
.card{position:fixed;z-index:2147483647;background:oklch(.985 .004 85);color:oklch(.18 .01 70);border:1px solid oklch(.90 .008 82);
 border-radius:14px;box-shadow:0 8px 28px rgba(0,0,0,.14);min-width:240px;max-width:340px;overflow:hidden}
@media(prefers-color-scheme:dark){.card{background:oklch(.20 .012 72);color:oklch(.92 .006 85);border-color:oklch(.30 .012 72)}}
.hd{display:flex;align-items:center;gap:8px;padding:8px 12px;font-weight:600;border-bottom:1px solid oklch(.90 .008 82)}
.dot{width:16px;height:16px;border-radius:5px;background:oklch(.82 .17 84)}
.hd .p{opacity:.55;font-weight:500}
button{all:unset;box-sizing:border-box;display:flex;flex-direction:row;align-items:center;gap:10px;width:100%;padding:8px 12px;cursor:pointer}
button:hover,button:focus-visible{background:oklch(.94 .008 82)}
@media(prefers-color-scheme:dark){button:hover,button:focus-visible{background:oklch(.24 .014 74)}}
.tx{display:flex;flex-direction:column;min-width:0}
.tile{flex:none;width:28px;height:28px;border-radius:8px;background:oklch(.94 .008 82);color:oklch(.38 .01 72);display:grid;place-items:center;font-weight:600;font-size:12px}
@media(prefers-color-scheme:dark){.tile{background:oklch(.28 .014 74);color:oklch(.78 .008 82)}}
.s{opacity:.6;font-size:12px}.muted{padding:10px 12px;opacity:.65}
.row{display:flex;gap:8px;padding:8px 12px 12px;justify-content:flex-end}
.row button{width:auto;justify-content:center;border:1px solid oklch(.90 .008 82);border-radius:12px;padding:7px 14px}
.row button.primary{background:oklch(.82 .17 84);border-color:oklch(.82 .17 84);color:oklch(.18 .01 70);font-weight:600}
.body{padding:10px 12px}
.foot{border-top:1px solid oklch(.90 .008 82);font-size:12px;opacity:.7}
@media(prefers-color-scheme:dark){.foot,.hd{border-color:oklch(.30 .012 72)}.row button{border-color:oklch(.30 .012 72)}}
`
let host: HTMLElement | undefined
let root: ShadowRoot | undefined
function ui(): ShadowRoot {
  if (!root) {
    host = document.createElement('div')
    root = host.attachShadow({ mode: 'closed' })
    const st = document.createElement('style')
    st.textContent = CSS
    root.append(st)
    document.documentElement.append(host)
  }
  return root
}
function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text = '', on?: (e: Event) => void) {
  const e = document.createElement(tag)
  if (cls) e.className = cls
  if (text) e.textContent = text
  if (on) e.addEventListener('click', (ev) => { if (ev.isTrusted) on(ev) })
  return e
}
function header() {
  const h = el('div', 'hd'); h.append(el('span', 'dot'), 'Beebeeb', el('span', 'p', 'Pass')); return h
}
function place(card: HTMLElement, anchor: HTMLElement) {
  const r = anchor.getBoundingClientRect()
  card.style.left = `${Math.max(8, Math.min(r.left, innerWidth - 348))}px`
  card.style.top = `${Math.min(r.bottom + 4, innerHeight - 60)}px`
}
let menuCard: HTMLElement | undefined
const closeMenu = () => { menuCard?.remove(); menuCard = undefined }
let toastTimer: number | undefined
function toast(msg: string) {
  const c = el('div', 'card'); c.style.right = '16px'; c.style.bottom = '16px'
  c.append(el('div', 'body', msg)); ui().append(c)
  clearTimeout(toastTimer); toastTimer = window.setTimeout(() => c.remove(), 2500)
}

// ---- inline menu ----
let neverHere = false

async function openMenu(input: HTMLInputElement, role: Role) {
  closeMenu()
  const card = el('div', 'card'); menuCard = card
  card.append(header())
  const body = el('div'); card.append(body)
  ui().append(card); place(card, input)

  const addFoot = (never = true) => {
    if (!never) return
    const f = el('div', 'foot'); f.append(el('button', '', 'Never offer on this site', async () => {
      await send({ t: 'never', on: true }); neverHere = true; closeMenu()
    })); card.append(f)
  }
  const fillFrom = async (it: { vaultId: string; id: string }) => {
    const r = await send({ t: 'fill', vaultId: it.vaultId, id: it.id })
    closeMenu()
    if (r.ok && r.data) fillLogin(input, r.data.username, r.data.password)
    else toast(r.error === 'locked' ? 'Pass is locked' : 'Could not fill')
  }

  if (role === 'new-password') {
    body.append(el('button', '', 'Generate strong password', async () => {
      const r = await send({ t: 'generate' })
      closeMenu()
      if (!r.ok || !r.password) return toast('Could not generate a password')
      const pw = r.password
      for (const i of inputsIn(scopeOf(input))) if (roleOf(i) === 'new-password') setValue(i, pw)
      toast('Password filled. Beebeeb Pass will offer to save it.')
    }))
    addFoot(); return
  }
  const r = await send({ t: 'list' })
  if (!menuCard) return
  if (r.never) { neverHere = true; closeMenu(); return }
  if (!r.ok) { body.append(el('div', 'muted', 'Beebeeb Pass is unavailable.')); return }
  if (r.state && r.state !== 'unlocked') {
    body.append(el('div', 'muted', r.state === 'locked' ? 'Pass is locked. Open the Beebeeb Pass icon to unlock.' : 'Sign in with the Beebeeb Pass icon.'))
    addFoot(); return
  }
  if (!r.items?.length) { body.append(el('div', 'muted', 'No saved logins for this site.')); addFoot(); return }
  for (const it of r.items) {
    const b = el('button', '', '', () => void fillFrom(it))
    const tx = el('span', 'tx'); tx.append(el('span', '', it.title)); if (it.sub) tx.append(el('span', 's', it.sub))
    b.append(el('span', 'tile', (it.title.trim()[0] ?? '?').toUpperCase()), tx)
    body.append(b)
  }
  addFoot()
}

function fillLogin(origin: HTMLInputElement, username: string, password: string) {
  const fields = inputsIn(scopeOf(origin)).filter((i) => roleOf(i) === 'username' || roleOf(i) === 'password')
  const pw = fields.find((i) => roleOf(i) === 'password')
  const user = fields.filter((i) => roleOf(i) === 'username' && (!pw || (i.compareDocumentPosition(pw) & Node.DOCUMENT_POSITION_FOLLOWING))).pop()
  if (user && username) setValue(user, username)
  if (pw && password) setValue(pw, password)
  // Two-step logins: only the username is on screen; the password page opens its own menu.
  if (!pw && !user) setValue(origin, username || password)
}

document.addEventListener('focusin', (e) => {
  const t = e.target
  if (neverHere || !(t instanceof HTMLInputElement)) return
  const role = roleOf(t)
  if (role === 'otp' || !role) return closeMenu()
  const kind = formKind(inputsIn(scopeOf(t)).map(roleOf))
  // A bare text field is only a login field when the form has a password or the page says it is a username.
  if (role === 'username' && kind === 'none' && !/username/.test(t.autocomplete)) return closeMenu()
  void openMenu(t, role)
}, true)
document.addEventListener('mousedown', (e) => { if (menuCard && e.target !== host) closeMenu() }, true)
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeMenu() }, true)

// ---- save / update prompt ----
let lastSubmit = 0
function capture(scope: ParentNode) {
  if (neverHere || Date.now() - lastSubmit < 1000) return
  const inputs = inputsIn(scope)
  const pwEl = inputs.find((i) => i.value && (roleOf(i) === 'new-password' || roleOf(i) === 'password'))
  if (!pwEl) return
  const user = inputs.filter((i) => i.value && roleOf(i) === 'username' && (i.compareDocumentPosition(pwEl) & Node.DOCUMENT_POSITION_FOLLOWING)).pop()
  lastSubmit = Date.now()
  void send({ t: 'submitted', username: user?.value ?? '', password: pwEl.value }).then((r) => {
    if (r.offer) showOffer(r.offer)
    // Page navigated away? The next page asks for the pending offer on load. SPA: ask again shortly.
    else setTimeout(() => void checkPending(), 1500)
  })
}
document.addEventListener('submit', (e) => { if (e.isTrusted && e.target instanceof HTMLFormElement) capture(e.target) }, true)
document.addEventListener('click', (e) => {
  const b = (e.target as Element | null)?.closest?.('button, input[type=submit], [role=button]')
  if (b && e.isTrusted) capture(b.closest('form') ?? document)
}, true)
document.addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.isTrusted && e.target instanceof HTMLInputElement && e.target.type === 'password') capture(scopeOf(e.target))
}, true)

function showOffer(o: NonNullable<Reply['offer']>) {
  closeMenu()
  const card = el('div', 'card'); card.style.right = '16px'; card.style.top = '16px'
  card.append(header())
  const who = o.username ? ` for ${o.username}` : ''
  card.append(el('div', 'body', o.kind === 'new' ? `Save this login${who} to Beebeeb Pass?` : `Update the saved password${who} for “${o.title}”?`))
  const row = el('div', 'row')
  const done = () => card.remove()
  row.append(
    el('button', '', 'Not now', async () => { await send({ t: 'dismiss' }); done() }),
    el('button', 'primary', o.kind === 'new' ? 'Save' : 'Update', async () => {
      const r = await send({ t: 'save' }); done(); toast(r.ok ? 'Saved to Beebeeb Pass' : 'Could not save')
    }))
  card.append(row); ui().append(card)
}
async function checkPending() {
  const r = await send({ t: 'pending' })
  if (r.never) neverHere = true
  else if (r.offer) showOffer(r.offer)
}
void checkPending()
