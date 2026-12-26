import { startVault } from '../../../ui/src/pass.ts'
import type { Vault } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, icon, settle, openVaultTab, canAdd } from './common.ts'
import { popover } from './menu.ts'

export const ALL_VAULTS = 'all'

/** The vault switcher: a list with counts (the open vault's count is known; the others arrive when read), All vaults, New vault. */
export function vaultSwitcher(anchor: HTMLElement, o: { vaults: Vault[]; current: string; counts: Record<string, number>; onPick(id: string): void }): void {
  let pop: { close(): void } | undefined
  const fmt = (n: number | undefined) => (n === undefined ? '' : n.toLocaleString('en-US'))
  const hints = new Map<string, HTMLElement>()
  const row = (v: Vault) => {
    const hint = h('span', { class: 'hint' }, fmt(o.counts[v.id]))
    hints.set(v.id, hint)
    return h('button', { class: 'pop-item' + (v.id === o.current ? ' on' : ''), type: 'button', role: 'menuitemradio', 'aria-checked': String(v.id === o.current),
      onclick: () => { pop?.close(); o.onPick(v.id) } },
      v.id === o.current ? icon('check', 16) : h('span', { class: 'ic-gap' }), h('span', { class: 'pi-l' }, v.name), hint)
  }
  pop = popover(anchor, 'vault-menu', 'Vaults', ...o.vaults.map(row),
    h('div', { class: 'menu-sep', role: 'separator' }),
    h('button', { class: 'pop-item' + (o.current === ALL_VAULTS ? ' on' : ''), type: 'button', role: 'menuitem', onclick: () => { pop?.close(); o.onPick(ALL_VAULTS) } },
      icon('layers', 16), h('span', { class: 'pi-l' }, 'All vaults')),
    ...(canAdd() ? [h('button', { class: 'pop-item', type: 'button', role: 'menuitem', onclick: () => { pop?.close(); openVaultTab() } }, icon('plus', 16), h('span', { class: 'pi-l' }, 'New vault'))] : []))
  for (const v of o.vaults) {
    if (o.counts[v.id] !== undefined) continue
    void settle(pass.items(v.id)).then((r) => { if (r.ok) hints.get(v.id)?.replaceChildren(fmt(r.v.filter((x) => !x.item.trashed && !x.item.archived).length)) })
  }
}

export async function screen(_root: HTMLElement, _v: PopupView): Promise<void> {
  const anchor = document.querySelector?.('.vault-btn') as HTMLElement | null
  const vaults = await pass.vaults()
  if (anchor) vaultSwitcher(anchor, { vaults, current: startVault(vaults)?.id ?? '', counts: {}, onPick: () => undefined })
}
