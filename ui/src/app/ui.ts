// Shared UI helpers: dialog, confirm, menu, segmented, switch, field, callout, pill, meter, empty state, avatar.
import { h, icon } from './dom.ts'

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
const layers: object[] = []
const isTop = (t: object) => layers[layers.length - 1] === t
const popLayer = (t: object) => { const i = layers.indexOf(t); if (i >= 0) layers.splice(i, 1) }

export function dialog(o: { title: string; body: (Node | string)[]; actions: HTMLButtonElement[]; label?: string; onClose?: () => void; role?: 'dialog' | 'alertdialog'; focusFirst?: HTMLElement }): { el: HTMLElement; close(): void } {
  const prev = document.activeElement as HTMLElement | null
  const titleId = `dlg-t-${++uid}`
  const x = h('button', { class: 'dlg-x ghost', type: 'button', 'aria-label': 'Close', onclick: () => close() }, icon('x', 14))
  const card = h('div', { class: 'dlg', role: o.role ?? 'dialog', 'aria-modal': 'true', ...(o.label ? { 'aria-label': o.label } : { 'aria-labelledby': titleId }) },
    h('div', { class: 'dlg-head' }, h('div', { class: 'dlg-title', id: titleId }, o.title), x),
    h('div', { class: 'dlg-body' }, ...o.body),
    ...(o.actions.length ? [h('div', { class: 'dlg-foot' }, ...o.actions)] : []))
  const scrim = h('div', { class: 'dlg-scrim' }, card)
  let closed = false
  const tok = {}
  layers.push(tok)
  function close() {
    if (closed) return
    closed = true
    popLayer(tok)
    document.removeEventListener('keydown', onKey, true)
    scrim.remove()
    try { prev?.focus() } catch { /* element gone */ }
    o.onClose?.()
  }
  function onKey(ev: KeyboardEvent) {
    if (!isTop(tok)) return
    if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); close(); return }
    if (ev.key !== 'Tab') return
    const f = focusables(card)
    if (!f.length) { ev.preventDefault(); return }
    const first = f[0]!, last = f[f.length - 1]!
    const a = document.activeElement
    if (ev.shiftKey && (a === first || !card.contains(a))) { ev.preventDefault(); last.focus() }
    else if (!ev.shiftKey && (a === last || !card.contains(a))) { ev.preventDefault(); first.focus() }
  }
  scrim.addEventListener('mousedown', (ev) => { if (ev.target === scrim) close() })
  document.addEventListener('keydown', onKey, true)
  document.body.append(scrim)
  const target = o.focusFirst ?? focusables(card).find((e) => e !== x) ?? focusables(card)[0]
  target?.focus()
  return { el: scrim, close }
}

export function confirmDialog(o: { title: string; body: string; confirm: string; cancel?: string; danger?: boolean }): Promise<boolean> {
  return new Promise((resolve) => {
    let done = false
    const settle = (v: boolean) => { if (!done) { done = true; resolve(v) } }
    const cancel = h('button', { class: 'ghost sm', type: 'button', onclick: () => { settle(false); d.close() } }, o.cancel ?? 'Cancel')
    const ok = h('button', { class: (o.danger ? 'danger' : 'primary') + ' sm', type: 'button', onclick: () => { settle(true); d.close() } }, o.confirm)
    const d = dialog({ title: o.title, body: [o.body], actions: [cancel, ok], role: 'alertdialog', focusFirst: o.danger ? cancel : ok, onClose: () => settle(false) })
  })
}

export type MenuItem = { label: string; icon?: string; hint?: string; danger?: boolean; disabled?: boolean; run: () => void }

export function menu(anchor: HTMLElement | { x: number; y: number }, groups: MenuItem[][], label: string): { el: HTMLElement; close(): void } {
  const prev = document.activeElement as HTMLElement | null
  const items: HTMLButtonElement[] = []
  const kids: Node[] = []
  groups.filter((g) => g.length).forEach((g, gi) => {
    if (gi > 0) kids.push(h('div', { class: 'menu-sep', role: 'separator' }))
    for (const it of g) {
      const b = h('button', { class: 'menu-item' + (it.danger ? ' danger' : ''), type: 'button', role: 'menuitem', disabled: it.disabled, tabindex: '-1',
        onclick: () => { close(); it.run() } },
        ...(it.icon ? [icon(it.icon, 14)] : []), it.label, ...(it.hint ? [h('span', { class: 'hint' }, it.hint)] : []))
      items.push(b)
      kids.push(b)
    }
  })
  const el = h('div', { class: 'menu', role: 'menu', 'aria-label': label }, ...kids)
  el.style.position = 'fixed'
  document.body.append(el)
  const r = 'getBoundingClientRect' in anchor ? anchor.getBoundingClientRect() : { left: anchor.x, top: anchor.y, bottom: anchor.y }
  const pos = placeMenu(r, { w: el.offsetWidth, h: el.offsetHeight }, { w: window.innerWidth, h: window.innerHeight })
  el.style.left = pos.left + 'px'
  el.style.top = pos.top + 'px'
  let closed = false
  const tok = {}
  layers.push(tok)
  function close() {
    if (closed) return
    closed = true
    popLayer(tok)
    document.removeEventListener('keydown', onKey, true)
    document.removeEventListener('mousedown', onDown, true)
    el.remove()
    try { prev?.focus() } catch { /* gone */ }
  }
  const enabled = () => items.filter((b) => !b.disabled)
  function onKey(ev: KeyboardEvent) {
    if (!isTop(tok)) return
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
