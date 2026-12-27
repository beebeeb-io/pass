// Shared bits of the in-page frame cards: the worker call, the events to the content script, and DOM builders.
// The frame is an extension page (trusted types are on), so every node is built with the DOM API.
import { logoMark } from '../../../ui/src/logo.ts'
import { MENU_MIN_AGE_MS } from '../detect.ts'
import type { FrameEvent, FrameOpen, Reply } from '../messages.ts'

export const AMBER = 'oklch(.82 .17 84)'

/** content.ts: the once-per-page auto Touch ID. Only a real click or focus in a login field, and only until it was tried (or cancelled) once on this page. */
export const autoUnlockFor = (gesture: FrameOpen['gesture'], role: FrameOpen['role'], spent: boolean): boolean =>
  !spent && gesture !== 'none' && (role === 'username' || role === 'password')

export function send<R = Reply>(m: unknown): Promise<R> {
  return new Promise((res) => {
    const fail = { ok: false, error: 'unavailable' } as unknown as R
    try { chrome.runtime.sendMessage(m, (r: R | undefined) => res(chrome.runtime.lastError || !r ? fail : r)) } catch { res(fail) }
  })
}
/** Tell the content script (the worker relays it to this tab's top frame). */
export const emit = (ev: FrameEvent): void => void send({ t: 'frameEvent', ev })

const openedAt = Date.now()
/** A press counts only if it is real (isTrusted) and the card has been open 500 ms, as before the card moved here. */
export const pressOk = (ev: Event): boolean => ev.isTrusted && Date.now() - openedAt >= MENU_MIN_AGE_MS

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text = '', on?: (e: Event) => void): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag)
  if (cls) e.className = cls
  if (text) e.textContent = text
  if (on) e.addEventListener('click', (ev) => { if (pressOk(ev)) on(ev) })
  return e
}

const NS = 'http://www.w3.org/2000/svg'
/** A stroked line icon: [tag, attributes] per shape. */
export function icon(size: number, shapes: [string, Record<string, string>][], round = true): SVGElement {
  const s = document.createElementNS(NS, 'svg')
  for (const [k, v] of Object.entries({ width: String(size), height: String(size), viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '2', 'stroke-linecap': 'round', ...(round ? { 'stroke-linejoin': 'round' } : {}) })) s.setAttribute(k, v)
  for (const [tag, attrs] of shapes) { const n = document.createElementNS(NS, tag); for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v); s.append(n) }
  return s
}
export const LOCK_IC = (): SVGElement => icon(16, [['rect', { x: '4', y: '11', width: '16', height: '10', rx: '2' }], ['path', { d: 'M8 11V8a4 4 0 0 1 8 0v3' }]])
export const SEARCH_IC = (): SVGElement => icon(16, [['circle', { cx: '11', cy: '11', r: '7' }], ['path', { d: 'm20 20-3.5-3.5' }]], false)
export const RET_IC = (): SVGElement => icon(12, [['path', { d: 'M20 5v7a3 3 0 0 1-3 3H5m0 0 4-4m-4 4 4 4' }]])

export function header(): HTMLElement {
  const h = el('div', 'hd'); const w = el('span'); w.append('beebeeb', el('span', 'io', '.io'))
  h.append(logoMark(16, AMBER), w, el('span', 'p', 'Pass')); return h
}

/** A login or code row: tile, title and sub line, and the return key. */
export function itemButton(it: { title: string; sub: string }, on: (e: Event) => void): HTMLButtonElement {
  const b = el('button', '', '', on)
  const tx = el('span', 'tx'); tx.append(el('span', 't', it.title)); if (it.sub) tx.append(el('span', 's', it.sub))
  const ret = el('span', 'ret'); ret.append(RET_IC())
  b.append(el('span', 'tile', (it.title.trim()[0] ?? '?').toUpperCase()), tx, ret)
  return b
}

/** Copy a password to the clipboard (kept: this text stands nowhere else). The label says it was copied. */
export function copyButton(text: string): HTMLButtonElement {
  const b = el('button', 'primary', 'Copy', () => {
    void send({ t: 'frameCopy', text }).then((r) => {
      if (r.ok) b.textContent = 'Copied'
      else emit({ t: 'toast', msg: 'Could not copy' })
    })
  })
  return b
}
/** Open the plans page in a new tab; the card stays open. */
export function plansButton(): HTMLButtonElement {
  return el('button', '', 'Choose a plan', () => void send({ t: 'openPlans' }))
}

/** What a card module gets from frame.ts. */
export interface Ctx {
  open: FrameOpen
  /** Put the card on screen (replaces the previous one) and keep the iframe sized to it. */
  mount(card: HTMLElement): void
  /** Draw the card again from the worker's current state (after an unlock). */
  redraw(): void
}
