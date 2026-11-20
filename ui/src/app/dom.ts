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
export const lockup = () => h('div', { class: 'lockup' }, h('span', { class: 'dot' }), 'Beebeeb', h('span', { class: 'product' }, 'Pass'))
export const ICONS: Record<string, string> = {
  copy: '<rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M5 15V6.5A2.5 2.5 0 0 1 7.5 4H15"/>',
  eye: '<path d="M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>',
  'eye-off': '<path d="M3 3l18 18"/><path d="M10.6 5.7A10 10 0 0 1 12 5.5c6.4 0 10 6.5 10 6.5a17 17 0 0 1-3.2 3.9M6.4 7.4A16.5 16.5 0 0 0 2 12s3.6 6.5 10 6.5a9.6 9.6 0 0 0 4-.9"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>',
  card: '<rect x="3" y="5.5" width="18" height="13" rx="2.5"/><path d="M3 10h18M7 15h3"/>',
  identity: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><circle cx="9" cy="11" r="2"/><path d="M6 16c.6-1.4 1.8-2 3-2s2.4.6 3 2M14.5 10h4M14.5 13.5h3"/>',
  note: '<path d="M6 3.5h8l4 4V20a.5.5 0 0 1-.5.5h-11A.5.5 0 0 1 6 20Z"/><path d="M14 3.5v4h4M9 12h6M9 15.5h6"/>',
  edit: '<path d="M4 20h4L19 9a2.1 2.1 0 0 0-3-3L5 17Z"/><path d="m14.5 7.5 3 3"/>',
  lock: '<rect x="5" y="10.5" width="14" height="9.5" rx="2.5"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>',
  back: '<path d="m15 5-7 7 7 7"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  vault: '<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><circle cx="12" cy="12" r="2.8"/>',
  key: '<circle cx="8" cy="15" r="3.5"/><path d="m10.5 12.5 8-8M15.5 7.5l2 2"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  gen: '<path d="M4 12a8 8 0 0 1 13.7-5.6L20 8.5M20 4v4.5h-4.5M20 12a8 8 0 0 1-13.7 5.6L4 15.5M4 20v-4.5h4.5"/>',
  import: '<path d="M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19.5h14"/>',
  gear: '<circle cx="12" cy="12" r="3"/><path d="M12 3.5v2.2M12 18.3v2.2M3.5 12h2.2M18.3 12h2.2M6 6l1.6 1.6M16.4 16.4 18 18M18 6l-1.6 1.6M7.6 16.4 6 18"/>',
  all: '<rect x="4" y="4" width="6.5" height="6.5" rx="1.8"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.8"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.8"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.8"/>',
  login: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5a13 13 0 0 1 0 17M12 3.5a13 13 0 0 0 0 17"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 12.5h10L18 7M9 7V4.5h6V7"/>',
  star: '<path d="m12 3.8 2.5 5.1 5.6.8-4 3.9.9 5.6-5-2.6-5 2.6.9-5.6-4-3.9 5.6-.8Z"/>',
  pin: '<path d="M9 4h6l-1 6 3 3v1.5H7V13l3-3Z"/><path d="M12 14.5V20"/>',
  more: '<circle cx="5.5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="18.5" cy="12" r="1.2"/>',
  'sh-star': '<path d="m12 4 2.4 5 5.4.7-4 3.8 1 5.4L12 16.2 7.2 18.9l1-5.4-4-3.8 5.4-.7Z"/>',
  'sh-archive': '<rect x="3.5" y="5" width="17" height="4" rx="1.5"/><path d="M5 9v9.5h14V9M10 13h4"/>',
  'sh-heart': '<path d="M12 19s-7-4.3-7-9.5A4 4 0 0 1 12 8a4 4 0 0 1 7 1.5C19 14.7 12 19 12 19Z"/>',
  'sh-send': '<path d="M20 4 10 14M20 4l-6 16-4-6-6-4Z"/>',
  'sh-users': '<circle cx="9" cy="9" r="3"/><path d="M3.5 19c.6-3 3-4.5 5.5-4.5s4.9 1.5 5.5 4.5M16 6.5a3 3 0 0 1 0 5.5M18.5 15c1.4.6 2.3 1.8 2.5 4"/>',
  'sh-plane': '<path d="M3 13.5 21 5l-4.5 15-4.2-5.2L9 18l.5-4.5Z"/>',
  'sh-terminal': '<path d="m5 8 4 4-4 4M11 17h8"/>',
  'sh-wifi': '<path d="M3.5 9a13 13 0 0 1 17 0M6.5 12.5a8.5 8.5 0 0 1 11 0M9.5 16a4 4 0 0 1 5 0"/><circle cx="12" cy="19" r=".8"/>',
  'sh-menu': '<path d="M4 7h16M4 12h16M4 17h16"/>',
  'sh-chev': '<path d="m9 6 6 6-6 6"/>',
  'sh-offline': '<path d="M3 3l18 18M8 5.5A9 9 0 0 1 21 11M16.5 12a5 5 0 0 0-3.2-1.4M5 11a9 9 0 0 1 2.2-1.9M8.5 15a5 5 0 0 1 2-1.1M12 19h.01"/>',
}
// The page may enforce Trusted Types (`require-trusted-types-for 'script'`): the one place that builds markup does it
// through the `bb-pass-icons` policy. Without trustedTypes the plain string is used.
let policy: { createHTML(s: string): unknown } | undefined
function trusted(markup: string): unknown {
  const tt = (globalThis as { trustedTypes?: { createPolicy(n: string, o: { createHTML(s: string): string }): { createHTML(s: string): unknown } } }).trustedTypes
  if (!tt) return markup
  policy ??= tt.createPolicy('bb-pass-icons', { createHTML: (s) => s })
  return policy.createHTML(markup)
}
/** Static, trusted markup only (never user data). */
export function icon(name: keyof typeof ICONS | string, size = 16): SVGSVGElement {
  const t = document.createElement('template')
  t.innerHTML = trusted(`<svg class="ic" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name]}</svg>`) as string
  return t.content.firstChild as SVGSVGElement
}

export const iconBtn = (name: string, label: string, on: () => void) =>
  h('button', { class: 'ib', type: 'button', title: label, 'aria-label': label, onclick: on }, icon(name))
export const tile = (item: { title: string; type?: string }, big = false) =>
  h('span', { class: 'tile' + (big ? ' lg' : '') }, item.type && ICONS[item.type] && item.type !== 'login' ? icon(item.type, big ? 22 : 16) : (item.title.trim()[0] ?? '?').toUpperCase())
export function toast(msg: string) {
  const t = h('div', { class: 'toast', role: 'status' }, msg)
  document.body.append(t)
  setTimeout(() => t.remove(), 1500)
}

export const navBtn = (ic: string, text: string, on: boolean, fn: () => void, count?: number) =>
  h('button', { class: 'nav' + (on ? ' on' : ''), type: 'button', 'aria-current': on ? 'page' : false, onclick: fn },
    icon(ic, 17), h('span', { class: 'nl' }, text), ...(count != null ? [h('span', { class: 'cnt' }, String(count))] : []))
