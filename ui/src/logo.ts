// The Beebeeb Pass product mark (amber tile, black b, key badge). One source for the full-tab app and the extension
// popup / inline menu / prompts. DOM-only, no chrome.* and no imports, so a content script can bundle it.
const SVG_NS = 'http://www.w3.org/2000/svg'
const B_GLYPH_PATH = 'M754 -19Q663 -19 600.0 12.0Q537 43 497.5 88.5Q458 134 437 179H423V0H128V1490H428V930H437Q457 974 495.5 1021.0Q534 1068 597.5 1100.0Q661 1132 756 1132Q880 1132 983.0 1068.0Q1086 1004 1147.5 876.0Q1209 748 1209 557Q1209 371 1149.0 242.5Q1089 114 986.0 47.5Q883 -19 754 -19ZM662 222Q779 222 840.5 316.0Q902 410 902 558Q902 705 841.0 798.5Q780 892 662 892Q546 892 483.5 801.0Q421 710 421 558Q421 406 484.0 314.0Q547 222 662 222Z'
const GLYPH_SCALE = 104 / 24
// Design INK, fixed: the product icon is a brand mark and must stay black in dark theme too.
const INK = '#1A1714'

function el(tag: string, attrs: Record<string, string>): SVGElement {
  const e = document.createElementNS(SVG_NS, tag)
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v)
  return e
}

/** The square product mark. `amber` is a CSS colour; pass a literal where `--amber` is not defined (shadow roots). */
export function logoMark(size: number, amber = 'var(--amber)'): SVGSVGElement {
  const svg = el('svg', { width: String(size), height: String(size), viewBox: '0 0 512 512', fill: 'none', 'aria-hidden': 'true', class: 'logo-mark' }) as SVGSVGElement
  if (svg.style) svg.style.flex = 'none'
  const g = el('g', { fill: INK, transform: 'translate(116.8 360.7) scale(0.1723 -0.1723)' })
  g.append(el('path', { d: B_GLYPH_PATH }))
  const glyph = el('g', {
    transform: `translate(${378 - 52} ${378 - 52}) scale(${GLYPH_SCALE.toFixed(4)})`, stroke: amber,
    'stroke-width': (13 / GLYPH_SCALE).toFixed(2), 'stroke-linecap': 'round', 'stroke-linejoin': 'round',
  })
  glyph.append(el('circle', { cx: '8', cy: '15', r: '3.5' }), el('path', { d: 'm10.5 12.5 8-8M15.5 7.5l2 2' }))
  svg.append(
    el('rect', { width: '512', height: '512', rx: '102', fill: amber }), g,
    el('circle', { cx: '378', cy: '378', r: '104', fill: amber }),
    el('circle', { cx: '378', cy: '378', r: '88', fill: INK }), glyph,
  )
  return svg
}
