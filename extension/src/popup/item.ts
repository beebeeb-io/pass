import { errMessage } from '../../../ui/src/pass.ts'
import { groupCode, usageKey, TYPE_LABEL } from '../../../ui/src/list.ts'
import { pickBlock } from '../../../ui/src/app/pick.ts'
import type { Item, ItemRow } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, app, h, icon, iconBtn, tile, totpLive, show, toast, track, st, lockBtn, armClear } from './common.ts'
import { editScreen } from './edit.ts'
import { go } from './router.ts'

export function itemScreen(vaultId: string, r: ItemRow, back: () => void) {
  st.onEsc = back
  track('item', vaultId, r.id)
  let it: Item = r.item
  const revealed = new Set<string>()
  const copy = async (value: string) => { await navigator.clipboard.writeText(value); await pass.touch(); void pass.recordUse(vaultId, r.id, usageKey(it), Date.now()); toast('Copied') }
  const sendLink = async () => {
    try {
      const l = await pass.sendCreate(vaultId, r.id, 86400, 1)
      await navigator.clipboard.writeText(l.url); await pass.touch(); toast('Send link copied (1 view, 24 h)')
    } catch (e) { toast(errMessage((e as Error).message) || 'Could not create link') }
  }
  const draw = () => {
    const field = (id: string, name: string, value: string, hidden: boolean) => {
      const shownHidden = hidden && !revealed.has(id)
      return h('div', { class: 'field' }, h('div', { class: 'k' }, name), h('div', { class: 'box' },
        h('div', { class: 'v' }, shownHidden ? '••••••••••••' : value),
        h('div', { class: 'actions' },
          ...(hidden ? [iconBtn(shownHidden ? 'eye' : 'eye-off', shownHidden ? 'Reveal' : 'Hide', () => { revealed.has(id) ? revealed.delete(id) : revealed.add(id); draw() })] : []),
          iconBtn('copy', 'Copy', () => void copy(value)))))
    }
    const code = (secret: string) => h('div', { class: 'field' }, h('div', { class: 'k' }, 'One-time code'),
      h('div', { class: 'box' }, totpLive(secret, (c, rg) => h('span', { class: 'codebox' }, h('span', { class: 'v big' }, groupCode(c)), rg)),
        h('div', { class: 'actions' }, iconBtn('copy', 'Copy code', () => void pass.totp(secret).then((st) => copy(st.code).then(() => armClear(st.code)))))))
    const scrolled = [document.scrollingElement, app.querySelector?.('.screen')].map((e) => (e as HTMLElement | null)?.scrollTop ?? 0)
    show(
      h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Back'),
        h('span', { class: 'bar-r' }, iconBtn('send', 'Copy a one-time Send link', () => void sendLink()), h('button', { class: 'edit', onclick: () => editScreen(vaultId, r, r.item.type, () => itemScreen(vaultId, r, back)) }, icon('edit', 14), 'Edit'), lockBtn())),
      h('div', { class: 'head detail' }, tile(it, true),
        h('div', {}, h('h1', {}, it.title), h('span', { class: 'tag' }, TYPE_LABEL[it.type] ?? it.type))),
      ...it.fields.map((f) => field(f.id, f.name, f.value, f.kind === 'hidden')),
      ...(it.totp ? [code(it.totp)] : []),
      ...it.urls.map((u, i) => field(`url${i}`, 'Website', u, false)),
      ...(it.notes ? [field('notes', 'Notes', it.notes, false)] : []),
      pickBlock(pass, vaultId, r, toast),
      h('p', { class: 'sub' }, `Changed ${new Date(it.updated).toLocaleString()}`),
      h('p', { class: 'note' }, icon('lock', 13), 'Encrypted on this device. Beebeeb can’t read this item.'),
    )
    ;[document.scrollingElement, app.querySelector?.('.screen')].forEach((e, i) => { if (e && scrolled[i]) (e as HTMLElement).scrollTop = scrolled[i]! })
  }
  st.openDetail = { vaultId, id: r.id, back, refresh: (next) => { r = next; it = next.item; draw() } }
  draw()
}


export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  const rows = v.vaultId ? await pass.items(v.vaultId) : []
  const r = rows.find((x) => x.id === v.itemId)
  const back = () => void go({ ...v, screen: 'list', itemId: undefined })
  if (r && v.vaultId) itemScreen(v.vaultId, r, back); else back()
}
