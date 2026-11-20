// Tiny DOM helpers and icons for the full-tab app. No chrome.* here.
export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Record<string, any> = {}, ...kids: (Node | string)[]) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (k === 'class') e.className = v
    else if (v === false || v == null) continue
    else e.setAttribute(k, v === true ? '' : String(v))
  }
  e.append(...kids)
  return e
}
const SVG_NS = 'http://www.w3.org/2000/svg'
type Tag = 'path' | 'rect' | 'circle' | 'line' | 'polyline'
type Shape = [tag: Tag, attrs: Record<string, string>]
const p = (d: string): Shape => ['path', { d }]
const c = (cx: number, cy: number, r: number): Shape => ['circle', { cx: String(cx), cy: String(cy), r: String(r) }]
const r = (x: number, y: number, w: number, hh: number, rx: number): Shape => ['rect', { x: String(x), y: String(y), width: String(w), height: String(hh), rx: String(rx) }]

const BASE: Record<string, Shape[]> = {
  copy: [r(9, 9, 11, 11, 2.5), p('M5 15V6.5A2.5 2.5 0 0 1 7.5 4H15')],
  eye: [p('M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12Z'), c(12, 12, 3)],
  'eye-off': [p('M3 3l18 18'), p('M10.6 5.7A10 10 0 0 1 12 5.5c6.4 0 10 6.5 10 6.5a17 17 0 0 1-3.2 3.9M6.4 7.4A16.5 16.5 0 0 0 2 12s3.6 6.5 10 6.5a9.6 9.6 0 0 0 4-.9'), p('M9.9 9.9a3 3 0 0 0 4.2 4.2')],
  search: [c(11, 11, 6.5), p('m16 16 4.5 4.5')],
  card: [r(3, 5.5, 18, 13, 2.5), p('M3 10h18M7 15h3')],
  identity: [r(3, 5, 18, 14, 2.5), c(9, 11, 2), p('M6 16c.6-1.4 1.8-2 3-2s2.4.6 3 2M14.5 10h4M14.5 13.5h3')],
  note: [p('M6 3.5h8l4 4V20a.5.5 0 0 1-.5.5h-11A.5.5 0 0 1 6 20Z'), p('M14 3.5v4h4M9 12h6M9 15.5h6')],
  edit: [p('M4 20h4L19 9a2.1 2.1 0 0 0-3-3L5 17Z'), p('m14.5 7.5 3 3')],
  lock: [r(5, 10.5, 14, 9.5, 2.5), p('M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5')],
  back: [p('m15 5-7 7 7 7')],
  plus: [p('M12 5v14M5 12h14')],
  vault: [r(3.5, 5, 17, 14, 2.5), c(12, 12, 2.8)],
  key: [c(8, 15, 3.5), p('m10.5 12.5 8-8M15.5 7.5l2 2')],
  clock: [c(12, 12, 8.5), p('M12 7.5V12l3 2')],
  gen: [p('M4 12a8 8 0 0 1 13.7-5.6L20 8.5M20 4v4.5h-4.5M20 12a8 8 0 0 1-13.7 5.6L4 15.5M4 20v-4.5h4.5')],
  import: [p('M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19.5h14')],
  gear: [c(12, 12, 3), p('M12 3.5v2.2M12 18.3v2.2M3.5 12h2.2M18.3 12h2.2M6 6l1.6 1.6M16.4 16.4 18 18M18 6l-1.6 1.6M7.6 16.4 6 18')],
  all: [r(4, 4, 6.5, 6.5, 1.8), r(13.5, 4, 6.5, 6.5, 1.8), r(4, 13.5, 6.5, 6.5, 1.8), r(13.5, 13.5, 6.5, 6.5, 1.8)],
  login: [c(12, 12, 8.5), p('M3.5 12h17M12 3.5a13 13 0 0 1 0 17M12 3.5a13 13 0 0 0 0 17')],
  trash: [p('M4 7h16M10 11v6M14 11v6M6 7l1 12.5h10L18 7M9 7V4.5h6V7')],
  star: [p('m12 3.8 2.5 5.1 5.6.8-4 3.9.9 5.6-5-2.6-5 2.6.9-5.6-4-3.9 5.6-.8Z')],
  pin: [p('M9 4h6l-1 6 3 3v1.5H7V13l3-3Z'), p('M12 14.5V20')],
  more: [c(5.5, 12, 1.2), c(12, 12, 1.2), c(18.5, 12, 1.2)],
  x: [p('M6 6l12 12M18 6 6 18')],
  check: [p('m5 12.5 4.5 4.5L19 7.5')],
  'chevron-right': [p('m9 6 6 6-6 6')],
  'chevron-down': [p('m6 9 6 6 6-6')],
  up: [p('m6 15 6-6 6 6')],
  down: [p('m6 9 6 6 6-6')],
  info: [c(12, 12, 8.5), p('M12 11v5.5M12 7.8v.2')],
  alert: [p('M12 4 3 19.5h18Z'), p('M12 10v4.5M12 17v.2')],
  shield: [p('M12 3.5 5 6v5.5c0 4.3 2.9 7.3 7 9 4.1-1.7 7-4.7 7-9V6Z'), p('m9 12 2.2 2.2L15 10')],
  mail: [r(3, 5.5, 18, 13, 2.5), p('m4 7.5 8 6 8-6')],
  phone: [p('M6.5 3.5h3l1.5 4-2 1.3a10 10 0 0 0 5.2 5.2l1.3-2 4 1.5v3a2 2 0 0 1-2 2A15.5 15.5 0 0 1 4.5 5.5a2 2 0 0 1 2-2Z')],
  calendar: [r(3.5, 5, 17, 15, 2.5), p('M3.5 10h17M8 3v4M16 3v4')],
  user: [c(12, 8.5, 3.5), p('M5 20c.8-3.6 3.5-5.5 7-5.5s6.2 1.9 7 5.5')],
  users: [c(9, 9, 3), p('M3.5 19c.6-3 3-4.5 5.5-4.5s4.9 1.5 5.5 4.5M16 6.5a3 3 0 0 1 0 5.5M18.5 15c1.4.6 2.3 1.8 2.5 4')],
  building: [r(5, 3.5, 14, 17, 1.5), p('M9 8h2M13 8h2M9 12h2M13 12h2M10 20.5V16h4v4.5')],
  laptop: [r(5, 5, 14, 10, 1.8), p('M2.5 19h19')],
  smartphone: [r(7, 3, 10, 18, 2.5), p('M11 18h2')],
  globe: [c(12, 12, 8.5), p('M3.5 12h17M12 3.5a13 13 0 0 1 0 17M12 3.5a13 13 0 0 0 0 17')],
  link: [p('M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3A4 4 0 0 0 11 18.7l1-1')],
  'link-out': [p('M14 4h6v6M20 4 11 13M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10')],
  paperclip: [p('m19.5 11-7.8 7.8a4.5 4.5 0 0 1-6.4-6.4l8.3-8.3a3 3 0 0 1 4.3 4.3l-8.3 8.3a1.5 1.5 0 0 1-2.1-2.1L15 8')],
  upload: [p('M12 16V5M7.5 9.5 12 5l4.5 4.5M5 19.5h14')],
  download: [p('M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19.5h14')],
  'log-out': [p('M10 4H6.5A1.5 1.5 0 0 0 5 5.5v13A1.5 1.5 0 0 0 6.5 20H10M15 8l4 4-4 4M19 12H9.5')],
  fingerprint: [p('M6 9.5a6 6 0 0 1 12 0M4.5 13c0-1 .1-2 .3-3M8 20c.5-1.5.8-3 .8-5a3.2 3.2 0 0 1 6.4 0c0 2.5.4 4.5 1.3 6M12 12v3c0 2-.3 3.5-.8 5M19.5 13v1.5c0 2-.3 3.5-.7 4.5')],
  passkey: [c(9.5, 8, 3.5), p('M3.5 19c.6-3 2.7-4.5 6-4.5M17 12v8M17 15h2.5M17 18h2'), c(17, 10.5, 2)],
  terminal: [p('m5 8 4 4-4 4M11 17h8')],
  'cloud-off': [p('M3 3l18 18M7.5 18.5a4.5 4.5 0 0 1-.8-8.9M10 6.2A6 6 0 0 1 18 11a3.8 3.8 0 0 1 1.6 6.4M7.5 18.5H16')],
  plane: [p('M3 13.5 21 5l-4.5 15-4.2-5.2L9 18l.5-4.5Z')],
  heart: [p('M12 19s-7-4.3-7-9.5A4 4 0 0 1 12 8a4 4 0 0 1 7 1.5C19 14.7 12 19 12 19Z')],
  file: [p('M6 3.5h8l4 4V20a.5.5 0 0 1-.5.5h-11A.5.5 0 0 1 6 20Z'), p('M14 3.5v4h4')],
  image: [r(3.5, 4.5, 17, 15, 2.5), c(9, 10, 1.6), p('m4 17 5-4.5 4 3.5 3-2.5 4 3.5')],
  sheet: [r(3.5, 4.5, 17, 15, 2.5), p('M3.5 9.5h17M3.5 14.5h17M9.5 4.5v15')],
  qr: [r(4, 4, 6, 6, 1), r(14, 4, 6, 6, 1), r(4, 14, 6, 6, 1), p('M14 14h2.5v2.5H14zM18 18h2M18 14v.5M14 19v1')],
  text: [p('M5 6.5V5h14v1.5M12 5v14M9.5 19h5')],
  hash: [p('M9 4 7.5 20M16.5 4 15 20M4.5 9h15.5M4 15h15.5')],
  bell: [p('M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 2h-15ZM10 20.5h4')],
  history: [p('M4 12a8 8 0 1 0 2.5-5.8L4 8.5M4 4v4.5h4.5M12 8v4.5l3 1.5')],
  send: [p('M20 4 10 14M20 4l-6 16-4-6-6-4Z')],
  archive: [r(3.5, 5, 17, 4, 1.5), p('M5 9v9.5h14V9M10 13h4')],
  server: [r(3.5, 4, 17, 6.5, 2), r(3.5, 13.5, 17, 6.5, 2), p('M7 7.2h.01M7 16.8h.01')],
  wifi: [p('M3.5 9a13 13 0 0 1 17 0M6.5 12.5a8.5 8.5 0 0 1 11 0M9.5 16a4 4 0 0 1 5 0'), c(12, 19, 0.8)],
  code: [p('m8 7-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14')],
  refresh: [p('M4 12a8 8 0 0 1 13.7-5.6L20 8.5M20 4v4.5h-4.5M20 12a8 8 0 0 1-13.7 5.6L4 15.5M4 20v-4.5h4.5')],
  minus: [p('M5 12h14')],
  'alert-circle': [c(12, 12, 8.5), p('M12 7.5v5M12 15.8v.2')],
  dot: [c(12, 12, 3)],
  menu: [p('M4 7h16M4 12h16M4 17h16')],
  offline: [p('M3 3l18 18M8 5.5A9 9 0 0 1 21 11M16.5 12a5 5 0 0 0-3.2-1.4M5 11a9 9 0 0 1 2.2-1.9M8.5 15a5 5 0 0 1 2-1.1M12 19h.01')],
}
const ALIASES: Record<string, string> = {
  'sh-star': 'star', 'sh-archive': 'archive', 'sh-heart': 'heart', 'sh-send': 'send', 'sh-users': 'users', 'sh-plane': 'plane',
  'hl-shield': 'shield', 'hl-heart': 'heart', 'hl-alert': 'alert-circle',
  'sh-terminal': 'terminal', 'sh-wifi': 'wifi', 'sh-menu': 'menu', 'sh-chev': 'chevron-right', 'sh-offline': 'offline',
}
export const ICONS: Record<string, Array<[tag: Tag, attrs: Record<string, string>]>> = { ...BASE }
for (const [alias, to] of Object.entries(ALIASES)) ICONS[alias] = BASE[to]!

/** Pure lookup: own keys only (never `__proto__`, `constructor`...), neutral dot fallback. */
export function iconData(name: string): Shape[] {
  return typeof name === 'string' && Object.hasOwn(ICONS, name) && Array.isArray(ICONS[name]) ? ICONS[name]! : ICONS.dot!
}

function svgEl(tag: string, attrs: Record<string, string>): SVGElement {
  const e = document.createElementNS(SVG_NS, tag)
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v)
  return e
}
/** Built with createElementNS only; `name` is never interpolated into markup. */
export function icon(name: string, size = 16): SVGSVGElement {
  const svg = svgEl('svg', {
    class: 'ic', width: String(size), height: String(size), viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor',
    'stroke-width': '1.7', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
  }) as SVGSVGElement
  for (const [tag, attrs] of iconData(name)) svg.append(svgEl(tag, attrs))
  return svg
}

// Product lockup (BBProductLockup, product "pass"): amber tile + black b + badge with the pass glyph.
const B_GLYPH_PATH = 'M754 -19Q663 -19 600.0 12.0Q537 43 497.5 88.5Q458 134 437 179H423V0H128V1490H428V930H437Q457 974 495.5 1021.0Q534 1068 597.5 1100.0Q661 1132 756 1132Q880 1132 983.0 1068.0Q1086 1004 1147.5 876.0Q1209 748 1209 557Q1209 371 1149.0 242.5Q1089 114 986.0 47.5Q883 -19 754 -19ZM662 222Q779 222 840.5 316.0Q902 410 902 558Q902 705 841.0 798.5Q780 892 662 892Q546 892 483.5 801.0Q421 710 421 558Q421 406 484.0 314.0Q547 222 662 222Z'
const GLYPH_SCALE = 104 / 24
// Design INK, fixed: the product icon is a brand mark and must stay black in dark theme too.
const INK = '#1A1714'
function productIcon(size: number): SVGSVGElement {
  const svg = svgEl('svg', { width: String(size), height: String(size), viewBox: '0 0 512 512', fill: 'none', 'aria-hidden': 'true' }) as SVGSVGElement
  if (svg.style) svg.style.flex = 'none'
  const g = svgEl('g', { fill: INK, transform: 'translate(116.8 360.7) scale(0.1723 -0.1723)' })
  g.append(svgEl('path', { d: B_GLYPH_PATH }))
  const glyph = svgEl('g', {
    transform: `translate(${378 - 52} ${378 - 52}) scale(${GLYPH_SCALE.toFixed(4)})`, stroke: 'var(--amber)',
    'stroke-width': (13 / GLYPH_SCALE).toFixed(2), 'stroke-linecap': 'round', 'stroke-linejoin': 'round',
  })
  for (const [tag, attrs] of ICONS.key!) glyph.append(svgEl(tag, attrs))
  svg.append(
    svgEl('rect', { width: '512', height: '512', rx: '102', fill: 'var(--amber)' }), g,
    svgEl('circle', { cx: '378', cy: '378', r: '104', fill: 'var(--amber)' }),
    svgEl('circle', { cx: '378', cy: '378', r: '88', fill: INK }), glyph,
  )
  return svg
}
// CSSOM write (allowed under style-src 'self', unlike a style attribute); tolerant of DOM stubs without .style.
function css(e: Element | null | undefined, text: string) {
  const st = (e as HTMLElement | undefined)?.style
  if (st) st.cssText += ';' + text
}
export function lockup(opts: { size?: number } = {}): HTMLElement {
  const size = opts.size ?? 26
  const root = h('div', { class: 'lockup' })
  css(root, `gap:${size * 14 / 52}px`)
  const word = h('span', { class: 'lockup-word' }, 'beebeeb', h('span', {}, '.io'))
  css(word, `font-weight:700;line-height:1;white-space:nowrap;color:var(--ink);font-size:${size * 34 / 52}px;letter-spacing:${-2 / 72}em`)
  css(word.lastChild as HTMLElement, 'color:var(--amber)')
  const label = h('span', { class: 'lockup-label' }, 'PASS')
  css(label, `font-family:var(--mono);font-weight:500;text-transform:uppercase;color:var(--ink-2);line-height:normal;font-size:${Math.max(size * 12 / 52, 9)}px;letter-spacing:.18em`)
  const col = h('span', { class: 'lockup-text' }, word, label)
  css(col, `display:inline-flex;flex-direction:column;gap:${size * 4 / 52}px`)
  root.append(productIcon(size), col)
  return root
}

const TILE_GLYPH: Record<string, string> = {
  note: 'note', card: 'card', identity: 'identity', passport: 'identity', driver_licence: 'identity', passkey: 'passkey',
  ssh: 'terminal', wifi: 'wifi', password: 'key', api_credential: 'code', document: 'file', custom: 'all',
}
export const iconBtn = (name: string, label: string, on: () => void) =>
  h('button', { class: 'ib', type: 'button', title: label, 'aria-label': label, onclick: on }, icon(name))
export const tile = (item: { title: string; type?: string }, big = false) =>
  h('span', { class: 'tile' + (big ? ' lg' : '') }, item.type && Object.hasOwn(TILE_GLYPH, item.type) ? icon(TILE_GLYPH[item.type]!, big ? 22 : 16) : (item.title.trim()[0] ?? '?').toUpperCase())
export function toast(msg: string) {
  const t = h('div', { class: 'toast', role: 'status' }, msg)
  document.body.append(t)
  setTimeout(() => t.remove(), 1500)
}

export const navBtn = (ic: string, text: string, on: boolean, fn: () => void, count?: number) =>
  h('button', { class: 'nav' + (on ? ' on' : ''), type: 'button', 'aria-current': on ? 'page' : false, onclick: fn },
    icon(ic, 17), h('span', { class: 'nl' }, text), ...(count != null ? [h('span', { class: 'cnt' }, String(count))] : []))
