import type { PopupView } from '../popup-state.ts'
import { pass, h, icon, openVaultTab } from './common.ts'
import { render, signOutAsked, openWordsOnSignOut } from './router.ts'
import { capCount } from './format.ts'

/** A small popover under its anchor: closes on an outside press, Escape or a pick. */
export function popover(anchor: HTMLElement, cls: string, label: string, ...kids: Node[]): { el: HTMLElement; close(): void } {
  const el = h('div', { class: 'pop ' + cls, role: 'menu', 'aria-label': label }, ...kids)
  document.body.append(el)
  const r = anchor.getBoundingClientRect?.()
  if (r) { el.style.left = Math.max(8, Math.round(r.left)) + 'px'; el.style.top = Math.round(r.bottom + 6) + 'px' }
  let closed = false
  const close = () => {
    if (closed) return
    closed = true
    document.removeEventListener?.('keydown', onKey, true)
    document.removeEventListener?.('mousedown', onDown, true)
    el.remove()
  }
  const onKey = (ev: KeyboardEvent) => { if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); close() } }
  const onDown = (ev: MouseEvent) => { if (!el.contains?.(ev.target as Node) && !anchor.contains?.(ev.target as Node)) close() }
  document.addEventListener?.('keydown', onKey, true)
  setTimeout(() => { if (!closed) document.addEventListener?.('mousedown', onDown, true) }, 0)
  return { el, close }
}

export const popItem = (ic: string, label: string, run: () => void, extra?: { hint?: string; badge?: string; danger?: boolean }) =>
  h('button', { class: 'pop-item' + (extra?.danger ? ' danger' : ''), type: 'button', role: 'menuitem', onclick: run },
    icon(ic, 16), h('span', { class: 'pi-l' }, label),
    ...(extra?.badge ? [h('span', { class: 'pi-badge' }, extra.badge)] : []), ...(extra?.hint ? [h('span', { class: 'hint' }, extra.hint)] : []))

/** Open the popup in a window of its own (a bigger, movable popup); this one closes. */
export async function openLarger(): Promise<void> {
  try {
    await chrome.windows.create({ url: chrome.runtime.getURL('popup.html#window'), type: 'popup', width: 440, height: 720 })
    try { window.close() } catch { /* a tab or a test */ }
  } catch { /* no windows API */ }
}

/** The hamburger menu: account with desktop status, Health, Settings, Larger window, Lock now, Sign out. */
export function menuScreen(anchor: HTMLElement, o: { account: string; health: number }): void {
  let pop: { close(): void } | undefined
  const run = (f: () => void | Promise<void>) => () => { pop?.close(); void f() }
  const status = h('span', { class: 'ac-sub' }, ' ')
  void (async () => {
    const st = pass.desktopStatus ? await pass.desktopStatus().catch(() => undefined) : undefined
    status.textContent = st?.paired ? 'Paired with the desktop app' : 'Not paired with the desktop app'
  })()
  const acct = h('div', { class: 'pop-account' },
    h('span', { class: 'avatar-i' }, (o.account.trim()[0] ?? '?').toUpperCase()),
    h('span', { class: 'ac-txt' }, h('span', { class: 'ac-t' }, o.account || 'Beebeeb account'), status),
    icon('chev', 14))
  pop = popover(anchor, 'main-menu', 'Menu', acct,
    h('div', { class: 'menu-sep', role: 'separator' }),
    popItem('pulse', 'Health', run(() => openVaultTab()), o.health ? { badge: capCount(o.health) } : undefined),
    popItem('sun', 'Settings', run(() => openVaultTab())),
    popItem('open', 'Larger window', run(openLarger)),
    popItem('lock', 'Lock now', run(async () => { await pass.lock(); await render() }), { hint: 'Ctrl+Shift+L' }),
    h('div', { class: 'menu-sep', role: 'separator' }),
    popItem('x', 'Sign out', run(() => signOutAsked(openWordsOnSignOut))))
}

/** The menu file is also a screen: it opens over the list. */
export async function screen(_root: HTMLElement, _v: PopupView): Promise<void> {
  const anchor = document.querySelector?.('.hb') as HTMLElement | null
  if (anchor) menuScreen(anchor, { account: '', health: 0 })
}
