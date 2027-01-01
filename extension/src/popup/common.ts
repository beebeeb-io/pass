import { logoMark } from '../../../ui/src/logo.ts'
import { plainError } from '../../../ui/src/pass/core.ts'
import { remotePass, leaveSignal } from '../remote.ts'
import { saveView } from '../popup-state.ts'
import { lockOnLeave } from '../immediate-lock.ts'
import type { Item, ItemRow, Vault } from '../../../ui/src/pass.ts'
import type { PlanState } from '../../../ui/src/pass/types.ts'
import { render } from './router.ts'

/** Set by init(): every import of popup.ts starts from a fresh page (the tests, too, bring a new document each time). */
export let pass!: ReturnType<typeof remotePass>
export let app!: HTMLElement

/** The popup's moving parts, shared by every screen file (a module cannot reassign another module's let). */
export const st: {
  /** Escape on a sub-screen = its Back/Cancel. Set at sub-screen entry, cleared on every root render. */
  onEsc: (() => void) | undefined
  /** The item detail on screen, if any: a vault change re-reads it (cleared by every other screen). */
  openDetail: { vaultId: string; id: string; back: () => void; refresh: (r: ItemRow) => void } | undefined
  /** The vaults as last read: their roles say what may be changed. */
  vaults: Vault[]
  /** The plan as last read: when it has ended, nothing can be added or changed. */
  plan: PlanState
  vAccount: string; vVault: string | undefined; vType: string | undefined; vQ: string; vScroll: number
} = { onEsc: undefined, openDetail: undefined, vaults: [], plan: 'full', vAccount: '', vVault: undefined, vType: undefined, vQ: '', vScroll: 0 }
/** Same rule as the vault tab: only a viewer, or a plan that has ended, cannot change items. */
export const readOnly = (vaultId: string): boolean => st.plan !== 'full' || st.vaults.find((v) => v.id === vaultId)?.role === 'viewer'
/** Only what can be stored: the plan is full. */
export const canAdd = (): boolean => st.plan === 'full'
export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Record<string, any> = {}, ...kids: (Node | string)[]) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (k === 'class') e.className = v
    else if (k === 'style') e.style.cssText = String(v) // CSSOM: the extension CSP drops a style attribute
    else e.setAttribute(k, v)
  }
  e.append(...kids)
  return e
}
export const lockup = () => {
  const mark = typeof document.createElementNS === 'function' ? logoMark(22) : h('span', { class: 'dot' })
  return h('div', { class: 'lockup', 'aria-label': 'Beebeeb Pass' }, mark, h('span', { class: 'wm' }, 'beebeeb', h('span', { class: 'io' }, '.io')), h('span', { class: 'product' }, 'PASS'))
}
export const ICONS: Record<string, string> = {
  key: '<circle cx="8" cy="15" r="3.5"/><path d="m10.5 12.5 8-8M15 8l2.5 2.5"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M5 15V6.5A2.5 2.5 0 0 1 7.5 4H15"/>',
  eye: '<path d="M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>',
  'eye-off': '<path d="M3 3l18 18"/><path d="M10.6 5.7A10 10 0 0 1 12 5.5c6.4 0 10 6.5 10 6.5a17 17 0 0 1-3.2 3.9M6.4 7.4A16.5 16.5 0 0 0 2 12s3.6 6.5 10 6.5a9.6 9.6 0 0 0 4-.9"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>',
  card: '<rect x="3" y="5.5" width="18" height="13" rx="2.5"/><path d="M3 10h18M7 15h3"/>',
  identity: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><circle cx="9" cy="11" r="2"/><path d="M6 16c.6-1.4 1.8-2 3-2s2.4.6 3 2M14.5 10h4M14.5 13.5h3"/>',
  note: '<path d="M6 3.5h8l4 4V20a.5.5 0 0 1-.5.5h-11A.5.5 0 0 1 6 20Z"/><path d="M14 3.5v4h4M9 12h6M9 15.5h6"/>',
  edit: '<path d="M4 20h4L19 9a2.1 2.1 0 0 0-3-3L5 17Z"/><path d="m14.5 7.5 3 3"/>',
  open: '<path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>',
  lock: '<rect x="5" y="10.5" width="14" height="9.5" rx="2.5"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>',
  back: '<path d="m15 5-7 7 7 7"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  gen: '<path d="M20 12a8 8 0 1 1-2.5-5.8M20 4v4.5h-4.5"/>',
  shield: '<path d="M12 3.5 5 6v5.5c0 4.2 2.8 7.4 7 9 4.2-1.6 7-4.8 7-9V6Z"/>',
  'shield-alert': '<path d="M12 3l7 3v6c0 4.5-3 8-7 9-4-1-7-4.5-7-9V6z"/><path d="M12 8v5M12 16v.5"/>',
  send: '<path d="M21 3 10 14M21 3l-7 18-4-7-7-4Z"/>',
  menu: '<path d="M4 7h16M4 12h16M4 17h10"/>',
  chev: '<path d="m6 9 6 6 6-6"/>',
  zap: '<path d="M13 3 5 13.5h6L10 21l8-10.5h-6Z"/>',
  pulse: '<path d="M3 12h4l2.5-6 4 12 2.5-6H21"/>',
  sun: '<circle cx="12" cy="12" r="3.5"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  layers: '<path d="m12 3.5 9 4.5-9 4.5L3 8Z"/><path d="m3 12.5 9 4.5 9-4.5M3 17l9 4.5 4.5-2.3"/>',
  check: '<path d="m5 12.5 4.5 4.5L19 7"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 12.5h10L18 7M9 7V4.5h6V7"/>',
  plane: '<path d="M3 13.5 21 5l-4.5 15-4.2-5.2L9 18l.5-4.5Z"/>',
}
export const SVGNS = 'http://www.w3.org/2000/svg'
export function svgEl(tag: string, attrs: Record<string, string>): SVGElement {
  const e = document.createElementNS(SVGNS, tag)
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v)
  return e
}
/** Built with createElementNS from the static ICONS table (own keys only; vault data can name any type). */
export function icon(name: string, size = 16): SVGSVGElement {
  const svg = svgEl('svg', { class: 'ic', width: String(size), height: String(size), viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.7', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' }) as SVGSVGElement
  const body = Object.hasOwn(ICONS, name) ? ICONS[name] : ''
  // ICONS values are our own self-closing <tag a="b"/> literals; no HTML parser (a Trusted Types sink) is involved.
  for (const [, tag, attrs] of body.matchAll(/<(\w+)((?:\s+[\w-]+="[^"]*")*)\s*\/>/g)) {
    svg.append(svgEl(tag, Object.fromEntries(Array.from(attrs.matchAll(/([\w-]+)="([^"]*)"/g), (m) => [m[1], m[2]]))))
  }
  return svg
}
export const iconBtn = (name: string, label: string, on: () => void) =>
  h('button', { class: 'ib', type: 'button', title: label, 'aria-label': label, onclick: on }, icon(name))
export const tile = (item: { title: string; type?: string }, big = false) =>
  h('span', { class: 'tile' + (big ? ' lg' : '') }, item.type && (item.type === 'login' || ICONS[item.type]) ? icon(item.type === 'login' ? 'key' : item.type, big ? 22 : 16) : (item.title.trim()[0] ?? '?').toUpperCase())

/** Countdown ring: the arc shrinks as the code ages, the number is seconds left. */
export function ring(remaining: number, period: number) {
  const r = 11, c = 2 * Math.PI * r
  const circle = (cls: string, extra: Record<string, string> = {}) => svgEl('circle', { cx: '14', cy: '14', r: String(r), class: cls, ...extra })
  const svg = svgEl('svg', { width: '28', height: '28', viewBox: '0 0 28 28' })
  svg.append(circle('trk'), circle('arc', { 'stroke-dasharray': String(c), 'stroke-dashoffset': String(c * (1 - remaining / period)), transform: 'rotate(-90 14 14)' }))
  return h('span', { class: 'ring' + (remaining <= 5 ? ' low' : '') }, svg, h('b', {}, String(remaining)))
}
/** One code + ring that re-renders itself every second while attached. */
export function totpLive(secret: string, mk: (code: string, ringEl: HTMLElement) => Node): HTMLElement {
  const box = h('span', { class: 'live' })
  const tick = async () => {
    if (!box.isConnected && box.dataset.seen) return clearInterval(timer)
    box.dataset.seen = '1'
    try { const st = await pass.totp(secret); box.replaceChildren(mk(st.code, ring(st.remaining, st.period))) }
    catch { box.replaceChildren(h('span', { class: 'bad' }, 'Invalid secret')); clearInterval(timer) }
  }
  const timer = setInterval(() => void tick(), 1000)
  void tick()
  return box
}
export const show = (...n: Node[]) => {
  const screen = h('div', { class: 'screen' }, ...n)
  // .screen is the list's own scroll container; scroll events do not bubble to the document.
  screen.addEventListener?.('scroll', () => {
    if (!app.querySelector?.('.search')) return // only the list's own scroll
    st.vScroll = Math.round(screen.scrollTop ?? 0)
    clearTimeout(scrollTimer)
    scrollTimer = setTimeout(() => track('list'), 200)
  }, { passive: true })
  app.replaceChildren(screen)
  if (!app.querySelector?.('.detail')) st.openDetail = undefined
  ;(app.querySelector?.('[autofocus]') as HTMLElement | null)?.focus?.()
}
export const markBad = (el: HTMLElement, on = true) => on ? el.setAttribute('aria-invalid', 'true') : el.removeAttribute('aria-invalid')
export function toast(msg: string, ms = 1500) {
  const t = h('div', { class: 'toast' }, msg)
  document.body.append(t)
  setTimeout(() => t.remove(), ms)
}

/** Where the popup is, saved on every change (popup-state.ts) so a reopen lands on the same screen. */
export type Where = 'list' | 'item' | 'new' | 'edit' | 'generator'
export function track(screen: Where, vaultId = st.vVault, itemId?: string) {
  if (!st.vAccount) return
  void saveView({ account: st.vAccount, screen, vaultId, itemId, type: st.vType, q: st.vQ || undefined, scroll: st.vScroll || undefined, at: Date.now() })
}
export const scroller = () => (document.querySelector('.screen') as HTMLElement | null) ?? (document.scrollingElement as HTMLElement | null | undefined)
let scrollTimer: ReturnType<typeof setTimeout> | undefined


export const isAuthDead = (e: unknown) => /\bhttp 401\b|unauthorized/i.test((e as Error)?.message ?? '')
export const openVaultTab = (hash = '') => void chrome.tabs.create({ url: chrome.runtime.getURL('vault.html') + hash })
export const errText = (e: unknown) => plainError((e as Error).message)
export const settle = <T,>(p: Promise<T>) => p.then((v) => ({ ok: true as const, v }), (e: unknown) => ({ ok: false as const, e }))
export const lockBtn = () => h('button', { class: 'ib', type: 'button', title: 'Lock', 'aria-label': 'Lock', onclick: async () => { await pass.lock(); await render() } }, icon('lock'))
/** A code copied from the popup arms the same 30 s clear the background runs. */
export const armClear = (text: string, secret = true) => { try { void chrome.runtime.sendMessage({ t: 'armClear', text, secret }) } catch { /* no background */ } }
export const emptyState = (ic: string, title: string, body: string, ...act: Node[]) =>
  h('div', { class: 'empty-state' }, h('span', { class: 'tile' }, icon(ic, 22)), h('h2', {}, title), ...(body ? [h('p', {}, body)] : []), ...act)
/** Load failure (frame 53's words, 29's layout): title, body, one Try again. */
export const errorView = (msg: string) => h('div', { class: 'error-view' },
  emptyState('shield', 'Cannot load your vault', 'Beebeeb is not reachable right now. Your items are safe and encrypted on this device.',
    h('button', { class: 'primary big retry', onclick: () => render() }, icon('gen', 16), 'Try again')),
  h('p', { class: 'sub detail-err', hidden: '' }, errText({ message: msg } as Error)))

declare const BB_E2E: string | undefined
let T0 = typeof performance !== 'undefined' ? performance.now() : 0
/** Speed measurement contract: ms from script start to a list the user can use. E2E builds only. */
export function markReady() {
  if (typeof BB_E2E !== 'string' || !BB_E2E || !document.body?.dataset || document.body.dataset.readyMs) return
  document.body.dataset.readyMs = String(Math.round(performance.now() - T0))
}
/** Stage timings for the speed runs (E2E builds only): ms from script start, read by measure.mjs as body.dataset.stages. */
export function mark(stage: string) {
  if (typeof BB_E2E !== 'string' || !BB_E2E || !document.body?.dataset) return
  document.body.dataset.stages = (document.body.dataset.stages ? document.body.dataset.stages + ' ' : '') + stage + ':' + Math.round(performance.now() - T0)
}
/** Stamp for other timings (health badge). */
export const sinceStart = () => Math.round(performance.now() - T0)
export const isE2E = () => typeof BB_E2E === 'string' && !!BB_E2E && !!document.body?.dataset

/** Start of a popup page: the pass connection, the page's own element, the keys and the scroll the screens share. */
export function init() {
  pass = remotePass()
  lockOnLeave(leaveSignal)
  app = document.getElementById('app')!
  Object.assign(st, { onEsc: undefined, openDetail: undefined, vaults: [], plan: 'full', vAccount: '', vVault: undefined, vType: undefined, vQ: '', vScroll: 0 })
  T0 = typeof performance !== 'undefined' ? performance.now() : 0
  document.addEventListener?.('keydown', (e) => { if (e.key === 'Escape' && st.onEsc && !e.defaultPrevented) { e.preventDefault(); st.onEsc() } })
  document.addEventListener?.('scroll', () => {
    if (!app.querySelector?.('.search')) return // only the list's own scroll
    st.vScroll = Math.round(scroller()?.scrollTop ?? 0)
    clearTimeout(scrollTimer)
    scrollTimer = setTimeout(() => track('list'), 200)
  }, { passive: true })
}
