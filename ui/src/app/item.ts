import { groupCode, TYPE_LABEL } from '../list.ts'
import type { ItemRow } from '../pass.ts'
import { copyText } from './clipboard.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, iconBtn, tile, toast } from './dom.ts'
import { pickBlock } from './pick.ts'

/** Hidden fields the user chose to show. The shell clears it when the selection changes or the app locks. */
export const revealed = new Set<string>()

export function itemPanel(ctx: Ctx, r: ItemRow): HTMLElement {
  const { pass } = ctx
  const it = r.item
  const field = (id: string, name: string, value: string, hidden: boolean) => {
    const masked = hidden && !revealed.has(id)
    return h('div', { class: 'field' }, h('div', { class: 'k' }, name), h('div', { class: 'box' },
      h('div', { class: 'v' }, masked ? '••••••••••••' : value),
      h('div', { class: 'actions' },
        ...(hidden ? [iconBtn(masked ? 'eye' : 'eye-off', masked ? 'Reveal' : 'Hide', () => { revealed.has(id) ? revealed.delete(id) : revealed.add(id); ctx.go({ k: 'item' }) })] : []),
        iconBtn('copy', `Copy ${name}`, () => void copyText(pass, value, name)))))
  }
  const code = h('div', { class: 'field' }, h('div', { class: 'k' }, 'One-time code'), h('div', { class: 'box' }, totpLive(ctx, it.totp ?? '')))
  return h('article', { class: 'item' },
    h('div', { class: 'head' }, tile(it, true), h('div', { class: 'grow' }, h('h1', {}, it.title), h('span', { class: 'tag' }, TYPE_LABEL[it.type] ?? it.type)),
      h('button', { class: 'edit', type: 'button', onclick: () => ctx.go({ k: 'edit', row: r, type: it.type }) }, icon('edit', 14), 'Edit')),
    ...it.fields.map((f) => field(f.id, f.name, f.value, f.kind === 'hidden')),
    ...(it.totp ? [code] : []),
    ...it.urls.map((u, i) => field(`url${i}`, 'Website', u, false)),
    ...(it.notes ? [field('notes', 'Notes', it.notes, false)] : []),
    pickBlock(pass, ctx.vault.id, r, toast),
    h('p', { class: 'sub' }, `Changed ${new Date(it.updated).toLocaleString()}`))
}

function totpLive(ctx: Ctx, secret: string): HTMLElement {
  const { pass } = ctx
  const box = h('span', { class: 'live' })
  const tick = async () => {
    if (!box.isConnected && box.dataset.seen) return clearInterval(timer)
    box.dataset.seen = '1'
    try {
      const st = await pass.totp(secret)
      box.replaceChildren(h('span', { class: 'v big' }, groupCode(st.code)), h('span', { class: 'ring-n' + (st.remaining <= 5 ? ' low' : '') }, `${st.remaining}s`),
        iconBtn('copy', 'Copy code', () => void copyText(pass, st.code, 'Code')))
    } catch { box.replaceChildren(h('span', { class: 'bad' }, 'Invalid secret')); clearInterval(timer) }
  }
  const timer = setInterval(() => void tick(), 1000)
  void tick()
  return box
}
