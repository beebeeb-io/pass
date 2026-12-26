// "Fill into this tab" for the popup and the vault tab. Pure UI over PassApi (no chrome.*): the worker picks the tab,
// checks the site again and sends the fill data to that tab's content script. A site the login is not saved for gets
// a one-line confirmation first.
import { urlMatches } from '../detect.ts'
import type { Item, PassApi } from '../pass.ts'

export const confirmLine = (title: string, host: string) => `Fill ${title} into ${host}?`
/** Does this login already belong to the target page (no confirmation needed)? */
export const savedFor = (item: Pick<Item, 'urls'>, url: string) => item.urls.some((u) => urlMatches(u, url))

export function pickBlock(pass: PassApi, vaultId: string, row: { id: string; item: Item }, toast: (m: string) => void): HTMLElement {
  const box = document.createElement('div')
  box.className = 'pick'
  if (row.item.type !== 'login' || row.item.bb_account === true || !pass.pickTarget || !pass.fillPick) return box
  const el = (tag: string, cls: string, text: string, on?: () => void) => {
    const e = document.createElement(tag); e.className = cls; e.textContent = text
    if (on) { e.setAttribute('type', 'button'); e.addEventListener('click', on) }
    return e
  }
  const run = async (host: string) => {
    try { await pass.fillPick!(vaultId, row.id, host); toast(`Filled into ${host}`) } catch (e) { toast((e as Error).message) }
    box.replaceChildren()
  }
  void pass.pickTarget().then((t) => {
    if (!t) return
    const ask = () => box.replaceChildren(
      el('div', 'sub', confirmLine(row.item.title, t.host)),
      el('button', 'primary', 'Fill', () => void run(t.host)),
      el('button', 'link', 'Cancel', idle))
    const idle = () => box.replaceChildren(el('button', 'chip', `Fill into ${t.host}`, () => (savedFor(row.item, t.url) ? void run(t.host) : ask())))
    idle()
  }, () => {})
  return box
}
