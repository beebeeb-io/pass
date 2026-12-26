// Shared UI helpers: dialog, confirm, menu, segmented, switch, field, callout, pill, meter, empty state, avatar.
import { h, icon } from './dom.ts'
import { readablePassword } from './pwtext.ts'

export const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'

const focusables = (root: HTMLElement): HTMLElement[] =>
  [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((e) => !e.hasAttribute('hidden') && e.getAttribute('aria-hidden') !== 'true')

/** Position a box of (w,h) under an anchor rect (or at a point), flipping up / left so it stays inside the viewport. */
export function placeMenu(
  at: { left: number; top: number; bottom: number }, box: { w: number; h: number }, vp: { w: number; h: number }, gap = 4,
): { left: number; top: number } {
  let top = at.bottom + gap
  if (top + box.h > vp.h - 4) {
    const up = at.top - gap - box.h
    top = up >= 4 ? up : Math.max(4, vp.h - 4 - box.h)
  }
  let left = at.left
  if (left + box.w > vp.w - 4) left = Math.max(4, vp.w - 4 - box.w)
  return { left, top }
}

let uid = 0
/** The open dialogs and menus, each by its own close. */
const layers: (() => void)[] = []
const isTop = (t: () => void) => layers[layers.length - 1] === t
const popLayer = (t: () => void) => { const i = layers.indexOf(t); if (i >= 0) layers.splice(i, 1) }

/** Pass is locked or signed out: no menu or dialog may stay over the lock screen. */
export function closeOverlays(): void {
  for (const close of [...layers].reverse()) close()
  // the share dialogs, the vaults menu and the palette are not in that list
  document.querySelectorAll?.('body > .dlg-scrim, body > .menu, body > .vmenu, body > .cmdk-scrim').forEach((e) => e.remove())
}

export function dialog(o: { title: string; body: (Node | string)[]; actions: HTMLButtonElement[]; label?: string; onClose?: () => void; role?: 'dialog' | 'alertdialog'; focusFirst?: HTMLElement; canClose?: () => boolean }): { el: HTMLElement; close(): void } {
  const prev = document.activeElement as HTMLElement | null
  const titleId = `dlg-t-${++uid}`
  const x = h('button', { class: 'dlg-x ghost', type: 'button', 'aria-label': 'Close', onclick: () => close() }, icon('x', 14))
  const card = h('div', { class: 'dlg', role: o.role ?? 'dialog', 'aria-modal': 'true', ...(o.label ? { 'aria-label': o.label } : { 'aria-labelledby': titleId }) },
    h('div', { class: 'dlg-head' }, h('div', { class: 'dlg-title', id: titleId }, o.title), x),
    h('div', { class: 'dlg-body' }, ...o.body),
    ...(o.actions.length ? [h('div', { class: 'dlg-foot' }, ...o.actions)] : []))
  const scrim = h('div', { class: 'dlg-scrim' }, card)
  let closed = false
  const layerClose = () => close(true)
  layers.push(layerClose)
  function close(force = false) {
    if (closed) return
    if (!force && o.canClose && !o.canClose()) return
    closed = true
    popLayer(layerClose)
    document.removeEventListener('keydown', onKey, true)
    scrim.remove()
    try { prev?.focus() } catch { /* element gone */ }
    o.onClose?.()
  }
  function onKey(ev: KeyboardEvent) {
    if (!isTop(layerClose)) return
    if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); close(); return }
    if (ev.key !== 'Tab') return
    const f = focusables(card)
    if (!f.length) { ev.preventDefault(); return }
    const first = f[0]!, last = f[f.length - 1]!
    const a = document.activeElement
    if (ev.shiftKey && (a === first || !card.contains(a))) { ev.preventDefault(); last.focus() }
    else if (!ev.shiftKey && (a === last || !card.contains(a))) { ev.preventDefault(); first.focus() }
  }
  // Not the second press of the double-click that opened the dialog.
  scrim.addEventListener('mousedown', (ev) => { if (ev.target === scrim && ev.detail < 2) close() })
  document.addEventListener('keydown', onKey, true)
  document.body.append(scrim)
  const target = o.focusFirst ?? focusables(card).find((e) => e !== x) ?? focusables(card)[0]
  target?.focus()
  return { el: scrim, close }
}

/** A danger button works only after this long: the second click of a double-click, or a second Enter, never lands on it. */
const ARM_MS = 500

/** A question. `danger`: focus starts on the safe button ("Keep it" unless `cancel` says otherwise) and Enter never confirms by itself.
 *  `link`: an optional text link in the body; it answers false, closes the question, then runs (no confirm). */
export function confirmDialog(o: { title: string; body: string; confirm: string; cancel?: string; danger?: boolean; link?: { label: string; run(): void } }): Promise<boolean> {
  return new Promise((resolve) => {
    let done = false
    const settle = (v: boolean) => { if (!done) { done = true; resolve(v) } }
    const cancel = h('button', { class: 'ghost sm', type: 'button', onclick: () => { settle(false); d.close() } }, o.cancel ?? (o.danger ? 'Keep it' : 'Cancel'))
    const ok = h('button', { class: (o.danger ? 'danger' : 'primary') + ' sm', type: 'button', onclick: () => { settle(true); d.close() } }, o.confirm)
    const link = o.link
      ? h('button', { class: 'link', type: 'button', style: 'align-self:flex-start;font-size:var(--fs-sub);line-height:var(--lh-sub);color:var(--ink);text-decoration:underline;text-underline-offset:2px' }, o.link.label)
      : undefined
    const d = dialog({ title: o.title, body: link ? [o.body, link] : [o.body], actions: [cancel, ok], role: 'alertdialog', focusFirst: o.danger ? cancel : ok, onClose: () => settle(false) })
    if (link && o.link) link.addEventListener('click', () => { settle(false); d.close(); o.link!.run() })
    if (o.danger) {
      ok.disabled = true
      ok.style.opacity = '1' // looks as it will be, instead of fading in
      setTimeout(() => { ok.disabled = false; ok.style.opacity = '' }, ARM_MS)
    }
  })
}

export type MenuItem = { label: string; icon?: string; hint?: string; danger?: boolean; disabled?: boolean; tile?: boolean; run: () => void }

export function menu(anchor: HTMLElement | { x: number; y: number }, groups: MenuItem[][], label: string, cls = ''): { el: HTMLElement; close(): void } {
  const prev = document.activeElement as HTMLElement | null
  const items: HTMLButtonElement[] = []
  const kids: Node[] = []
  groups.filter((g) => g.length).forEach((g, gi) => {
    if (gi > 0) kids.push(h('div', { class: 'menu-sep', role: 'separator' }))
    for (const it of g) {
      const b = h('button', { class: 'menu-item' + (it.danger ? ' danger' : ''), type: 'button', role: 'menuitem', disabled: it.disabled, tabindex: '-1',
        onclick: () => { close(); it.run() } },
        ...(it.icon ? [it.tile ? h('span', { class: 'mi-tile' }, icon(it.icon, 16)) : icon(it.icon, 14)] : []), it.label, ...(it.hint ? [h('span', { class: 'hint' }, it.hint)] : []))
      items.push(b)
      kids.push(b)
    }
  })
  const el = h('div', { class: 'menu' + (cls ? ' ' + cls : ''), role: 'menu', 'aria-label': label }, ...kids)
  el.style.position = 'fixed'
  document.body.append(el)
  const r = 'getBoundingClientRect' in anchor ? anchor.getBoundingClientRect() : { left: anchor.x, top: anchor.y, bottom: anchor.y }
  const pos = placeMenu(r, { w: el.offsetWidth, h: el.offsetHeight }, { w: window.innerWidth, h: window.innerHeight })
  el.style.left = pos.left + 'px'
  el.style.top = pos.top + 'px'
  let closed = false
  layers.push(close)
  function close() {
    if (closed) return
    closed = true
    popLayer(close)
    document.removeEventListener('keydown', onKey, true)
    document.removeEventListener('mousedown', onDown, true)
    el.remove()
    try { prev?.focus() } catch { /* gone */ }
  }
  const enabled = () => items.filter((b) => !b.disabled)
  function onKey(ev: KeyboardEvent) {
    if (!isTop(close)) return
    const list = enabled()
    const i = list.indexOf(document.activeElement as HTMLButtonElement)
    if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); close() }
    else if (ev.key === 'ArrowDown') { ev.preventDefault(); list[(i + 1) % list.length]?.focus() }
    else if (ev.key === 'ArrowUp') { ev.preventDefault(); list[(i <= 0 ? list.length : i) - 1]?.focus() }
    else if (ev.key === 'Home') { ev.preventDefault(); list[0]?.focus() }
    else if (ev.key === 'End') { ev.preventDefault(); list[list.length - 1]?.focus() }
    else if (ev.key === 'Enter') { if (i >= 0) { ev.preventDefault(); list[i]!.click() } }
    else if (ev.key === 'Tab') close()
  }
  function onDown(ev: MouseEvent) { if (!el.contains(ev.target as Node)) close() }
  document.addEventListener('keydown', onKey, true)
  // defer so the click that opened the menu does not close it
  setTimeout(() => { if (!closed) document.addEventListener('mousedown', onDown, true) }, 0)
  enabled()[0]?.focus()
  return { el, close }
}

export function segmented<T extends string>(o: { label: string; options: { value: T; label: string; icon?: string }[]; value: T; onChange(v: T): void }): HTMLElement {
  const el = h('div', { class: 'seg', role: 'group', 'aria-label': o.label })
  const btns = o.options.map((op) => {
    const b = h('button', { type: 'button', 'aria-pressed': String(op.value === o.value), onclick: () => {
      btns.forEach((x, i) => x.setAttribute('aria-pressed', String(o.options[i]!.value === op.value)))
      o.onChange(op.value)
    } }, ...(op.icon ? [icon(op.icon, 13)] : []), op.label)
    return b
  })
  el.append(...btns)
  return el
}

export function toggleSwitch(o: { label: string; checked: boolean; disabled?: boolean; onChange(v: boolean): void }): HTMLInputElement {
  const i = h('input', { type: 'checkbox', role: 'switch', class: 'switch', 'aria-label': o.label })
  i.checked = o.checked
  i.disabled = !!o.disabled
  i.addEventListener('change', () => o.onChange(i.checked))
  return i
}

export function field(o: { label?: string; icon?: string; input: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement; actions?: HTMLElement[]; hint?: string; error?: string }): { el: HTMLElement; setError(msg?: string): void } {
  const id = `fld-${++uid}`
  if (!o.input.id) o.input.id = id
  const errId = `${o.input.id}-err`
  const err = h('div', { class: 'error', id: errId, role: 'alert' })
  const wrap = o.icon || o.actions?.length
    ? h('div', { class: 'inp' }, ...(o.icon ? [icon(o.icon, 14)] : []), o.input, ...(o.actions ?? []))
    : o.input
  if (wrap !== o.input) wrap.querySelector('svg')?.classList.add('ic')
  const el = h('div', { class: 'field' },
    ...(o.label ? [h('label', { class: 't-label', for: o.input.id }, o.label)] : []),
    wrap,
    ...(o.hint ? [h('div', { class: 'hint' }, o.hint)] : []),
    err)
  function setError(msg?: string) {
    err.textContent = msg ?? ''
    err.hidden = !msg
    const tgt = wrap !== o.input ? [o.input, wrap] : [o.input]
    if (msg) { for (const t of tgt) t.setAttribute('aria-invalid', 'true'); o.input.setAttribute('aria-describedby', errId) }
    else { for (const t of tgt) t.removeAttribute('aria-invalid'); o.input.removeAttribute('aria-describedby') }
  }
  setError(o.error)
  return { el, setError }
}

export function callout(o: { tone: 'info' | 'warn' | 'bad' | 'ok'; icon: string; title?: string; body: string | Node }): HTMLElement {
  return h('div', { class: 'callout ' + o.tone, role: o.tone === 'bad' ? 'alert' : 'status' },
    icon(o.icon, 16),
    h('div', {}, ...(o.title ? [h('b', {}, o.title)] : []), o.body))
}

export function pill(text: string, tone: 'neutral' | 'ok' | 'bad' | 'warn' = 'neutral', dot = false): HTMLElement {
  return h('span', { class: 'pill' + (tone === 'neutral' ? '' : ' ' + tone) }, ...(dot ? [h('span', { class: 'dot' })] : []), text)
}

export function strengthMeter(score: 0 | 1 | 2 | 3 | 4, label: string): HTMLElement {
  return h('div', { class: 'strength', 'data-v': String(score) }, h('i'), h('i'), h('i'), h('i'), h('span', {}, label))
}

export function emptyState(o: { icon: string; title: string; body?: string; actions?: HTMLElement[] }): HTMLElement {
  return h('div', { class: 'empty-state' },
    h('div', { class: 'tile lg' }, icon(o.icon, 22)),
    h('h2', {}, o.title),
    ...(o.body ? [h('p', {}, o.body)] : []),
    ...(o.actions?.length ? [h('div', { class: 'acts' }, ...o.actions)] : []))
}

const HUES = ['a', 'b', 'c', 'd', 'e']
export const avatarHue = (s: string): string => {
  let n = 0
  for (const ch of s.toLowerCase()) n = (n * 31 + ch.charCodeAt(0)) >>> 0
  return HUES[n % HUES.length]!
}
export const avatarInitial = (s: string): string => (s.trim()[0] ?? '?').toUpperCase()

export function avatar(nameOrEmail: string, size = 24): HTMLElement {
  const a = h('span', { class: 'avatar hue-' + avatarHue(nameOrEmail), 'aria-hidden': 'true' }, avatarInitial(nameOrEmail))
  a.style.width = a.style.height = size + 'px'
  a.style.fontSize = Math.round(size * 0.42) + 'px'
  return a
}

// ---- Look A components (task 20). Screens call these and never redraw them. ----
export type ItemKind = import('../pass.ts').ItemType

const TYPE_ICON: Record<string, string> = {
  login: 'user', note: 'note', card: 'card', identity: 'identity', passport: 'identity', driver_licence: 'identity',
  passkey: 'passkey', ssh: 'server', password: 'key', wifi: 'wifi', api_credential: 'code', document: 'file', custom: 'all',
}
const TYPE_WORD: Record<string, string> = {
  login: 'Login', note: 'Note', card: 'Card', identity: 'Identity', passport: 'Passport', driver_licence: 'Driving licence',
  passkey: 'Passkey', ssh: 'Server', password: 'Password', wifi: 'Wi-Fi', api_credential: 'API credential', document: 'Document', custom: 'Item',
}

/** The type's shape, muted: the type is told by shape and word (aria-label, tooltip), never by colour. */
export function typeIcon(type: ItemKind, size = 18): HTMLElement {
  const word = Object.hasOwn(TYPE_WORD, type) ? TYPE_WORD[type]! : 'Item'
  const el = h('span', { class: 'type-ic', role: 'img', 'aria-label': word, title: word }, icon(Object.hasOwn(TYPE_ICON, type) ? TYPE_ICON[type]! : 'dot', size))
  return el
}

/** Neutral tile with a globe (logins) or the type's shape; swapped for the site icon when the promise brings one. */
export function favTile(item: { title: string; type?: ItemKind }, size: number, iconUrl?: Promise<string | undefined>): HTMLElement {
  const login = !item.type || item.type === 'login'
  const el = h('span', { class: 'fav', 'aria-hidden': 'true' }, login ? icon('globe', Math.round(size * 0.5)) : typeIcon(item.type!, Math.round(size * 0.5)))
  el.style.width = el.style.height = size + 'px'
  el.style.borderRadius = Math.round(size * 0.26) + 'px'
  void iconUrl?.then((url) => {
    if (!url) return
    const img = h('img', { alt: '', src: url, draggable: 'false' })
    img.addEventListener('load', () => { el.replaceChildren(img); el.classList.add('has-icon') }, { once: true })
  }, () => undefined)
  return el
}

/** The + menu: one typed menu, muted icons, glass. */
export function typeMenu(anchor: HTMLElement, onPick: (k: ItemKind | 'generator' | 'import') => void): void {
  const types: ItemKind[] = ['login', 'note', 'card', 'identity', 'passkey', 'ssh']
  const pick = (k: ItemKind | 'generator' | 'import') => () => onPick(k)
  menu(anchor, [
    types.map((k) => ({ label: TYPE_WORD[k]!, icon: TYPE_ICON[k]!, tile: true, run: pick(k) })),
    [{ label: 'Generate password', icon: 'gen', tile: true, run: pick('generator') }, { label: 'Import', icon: 'import', tile: true, run: pick('import') }],
  ], 'New', 'type-menu')
}

const SVGNS = 'http://www.w3.org/2000/svg'
/** The 2FA countdown: a 40 px ring that empties as the code ages, seconds left in the middle. */
export function countdownRing(remaining: number, period: number): SVGElement {
  const R = 17, C = 2 * Math.PI * R
  const left = Math.max(0, Math.min(period, remaining))
  const frac = period > 0 ? left / period : 0
  const mk = (tag: string, a: Record<string, string>) => { const e = document.createElementNS(SVGNS, tag); for (const [k, v] of Object.entries(a)) e.setAttribute(k, v); return e }
  const svg = mk('svg', { class: 'cd-ring', width: '40', height: '40', viewBox: '0 0 40 40', role: 'img', 'aria-label': `${Math.ceil(left)} seconds left` })
  svg.append(
    mk('circle', { class: 'tr', cx: '20', cy: '20', r: String(R) }),
    mk('circle', { class: 'pr', cx: '20', cy: '20', r: String(R), 'stroke-dasharray': C.toFixed(2), 'stroke-dashoffset': (C * (1 - frac)).toFixed(2), transform: 'rotate(-90 20 20)' }))
  const tx = mk('text', { x: '20', y: '24', 'text-anchor': 'middle' })
  tx.textContent = String(Math.ceil(left))
  svg.append(tx)
  return svg
}

const COPIED_MS = 2000
const chip = () => h('span', { class: 'cf-chip', role: 'status', hidden: true }, icon('check', 14), 'Copied')
const copyBtn = (label: string, on: () => void) =>
  h('button', { class: 'cf-btn', type: 'button', title: 'Copy', 'aria-label': `Copy ${label}`, onclick: (e: Event) => { e.stopPropagation(); on() } }, icon('copy', 17))

/** Detail-view field: a click anywhere copies, a copy icon is always shown, "Copied" shows in place; a secret is masked with an eye. */
export function copyField(o: { icon: string; label: string; value: string; secret?: boolean; mono?: boolean; onCopy(): Promise<void>; actions?: HTMLElement[] }): HTMLElement {
  let shown = false
  const vl = h('div', { class: 'vl' })
  const paint = () => {
    vl.className = 'vl' + (o.mono && !o.secret ? ' mono' : '')
    if (o.secret && !shown) { vl.className += ' dots'; vl.textContent = '\u2022'.repeat(Math.min(16, Math.max(o.value.length, 1))) }
    else if (o.secret) vl.replaceChildren(readablePassword(o.value))
    else vl.textContent = o.value
  }
  paint()
  const note = chip()
  let timer: ReturnType<typeof setTimeout> | undefined
  const root = h('div', { class: 'cf', 'data-secret': o.secret ? '1' : false }, icon(o.icon, 18), h('div', { class: 'col' }, h('div', { class: 'lb' }, o.label), vl), note)
  const doCopy = async () => {
    try { await o.onCopy() } catch { return }
    root.classList.add('copied'); note.hidden = false
    clearTimeout(timer)
    timer = setTimeout(() => { root.classList.remove('copied'); note.hidden = true }, COPIED_MS)
  }
  root.append(...(o.actions ?? []), copyBtn(o.label, () => void doCopy()))
  if (o.secret) {
    const eye = h('button', { class: 'cf-btn cf-eye', type: 'button', title: 'Show', 'aria-label': `Show ${o.label}`, 'aria-pressed': 'false' }, icon('eye', 17))
    eye.addEventListener('click', (e) => {
      e.stopPropagation()
      shown = !shown
      eye.setAttribute('aria-pressed', String(shown)); eye.title = shown ? 'Hide' : 'Show'; eye.setAttribute('aria-label', `${shown ? 'Hide' : 'Show'} ${o.label}`)
      eye.replaceChildren(icon(shown ? 'eye-off' : 'eye', 17))
      paint()
    })
    root.append(eye)
  }
  root.addEventListener('click', (e) => { if (!(e.target as HTMLElement).closest('button, a')) void doCopy() })
  return root
}

/** Form field: icon and label inside, a click edits, a copy icon while it holds a value. */
export function editField(o: { icon: string; label: string; input: HTMLInputElement | HTMLTextAreaElement; actions?: HTMLElement[]; onCopy?: () => Promise<void> }): HTMLElement {
  if (!o.input.id) o.input.id = `ef-${++uid}`
  const copy = o.onCopy ? copyBtn(o.label, () => void o.onCopy!().catch(() => undefined)) : undefined
  const sync = () => { if (copy) copy.hidden = !o.input.value }
  const root = h('div', { class: 'ef' }, icon(o.icon, 18),
    h('div', { class: 'col' }, h('label', { class: 'lb', for: o.input.id }, o.label), o.input), ...(o.actions ?? []), ...(copy ? [copy] : []))
  o.input.addEventListener('input', sync)
  sync()
  root.addEventListener('click', (e) => { if (!(e.target as HTMLElement).closest('button, a, input, textarea')) o.input.focus() })
  return root
}
