import type { Ctx } from './ctx.ts'
import { h, lockup, navBtn } from './dom.ts'

/** The sidebar's vault list. */
export function vaultNav(ctx: Ctx): Node[] {
  return [
    h('div', { class: 'sec' }, 'Vaults'),
    ...ctx.vaults.map((v) => navBtn('vault', v.name || 'Vault', v.id === ctx.vault.id, () => void ctx.setVault(v))),
  ]
}

/** Shown instead of the app when the account has no vault. */
export function noVaults(_ctx: Ctx): HTMLElement {
  return h('div', { class: 'auth' }, lockup(), h('div', { class: 'empty' }, 'No vaults yet. Create your first one in the Beebeeb app.'))
}
