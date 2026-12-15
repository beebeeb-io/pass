import { TYPE_LABEL } from '../../../ui/src/list.ts'
import { blankItem, CONFLICT_MSG } from '../../../ui/src/edit.ts'
import type { Item, ItemRow, ItemType } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, icon, iconBtn, tile, show, track, st, lockBtn } from './common.ts'
import { render, go, notEnabledInstead } from './router.ts'

export const TYPES: ItemType[] = ['login', 'card', 'identity', 'note']
export function newScreen(vaultId: string, back: () => void) {
  st.onEsc = back
  track('new', vaultId)
  show(h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Back'), lockBtn()),
    h('h1', {}, 'New item'), h('p', { class: 'sub' }, 'What do you want to store?'),
    h('div', { class: 'group' }, ...TYPES.map((t) => h('button', { class: 'row', onclick: () => editScreen(vaultId, undefined, t, back) },
      tile({ title: TYPE_LABEL[t], type: t }), h('span', { class: 'txt' }, h('span', { class: 't' }, TYPE_LABEL[t]))))))
}

/** Edit or create an item: title, fields, websites, one-time secret, notes. Save pushes; a conflict keeps the draft on screen. */
export function editScreen(vaultId: string, row: ItemRow | undefined, type: ItemType, back: () => void) {
  st.onEsc = back
  const draft: Item = row ? structuredClone(row.item) : blankItem(type)
  const shownPw = new Set<string>()
  let confirmDelete = false
  const err = h('div', { class: 'error', hidden: '' })
  const fail = (msg: string, conflict = false) => {
    err.replaceChildren(msg, ...(conflict ? [h('button', { class: 'link', type: 'button', onclick: () => void render() }, 'Reload')] : []))
    err.removeAttribute('hidden')
  }
  const input = (value: string, on: (v: string) => void, attrs: Record<string, string> = {}) => {
    const i = h('input', { type: 'text', value, autocomplete: 'off', spellcheck: 'false', ...attrs })
    i.addEventListener('input', () => on(i.value))
    return i
  }
  const draw = () => {
    const fields = draft.fields.map((f, n) => h('div', { class: 'ed-field' },
      h('div', { class: 'ed-line' },
        input(f.name, (v) => { f.name = v }, { placeholder: 'Name', 'aria-label': 'Field name' }),
        iconBtn('trash', 'Remove field', () => { draft.fields.splice(n, 1); draw() })),
      h('div', { class: 'ed-line' },
        input(f.value, (v) => { f.value = v }, { placeholder: 'Value', 'aria-label': `${f.name || 'Field'} value`, ...(f.kind === 'hidden' && !shownPw.has(f.id) ? { type: 'password' } : {}) }),
        ...(f.kind === 'hidden' ? [iconBtn(shownPw.has(f.id) ? 'eye-off' : 'eye', shownPw.has(f.id) ? 'Hide' : 'Reveal', () => { shownPw.has(f.id) ? shownPw.delete(f.id) : shownPw.add(f.id); draw() })] : []),
        h('label', { class: 'ed-hide' }, (() => { const c = h('input', { type: 'checkbox' }); c.checked = f.kind === 'hidden'; c.addEventListener('change', () => { f.kind = c.checked ? 'hidden' : 'text'; draw() }); return c })(), 'Hidden'))))
    const urls = draft.urls.map((u, n) => h('div', { class: 'ed-line' },
      input(u, (v) => { draft.urls[n] = v }, { placeholder: 'https://example.com', 'aria-label': 'Website' }),
      iconBtn('trash', 'Remove website', () => { draft.urls.splice(n, 1); draw() })))
    const notes = h('textarea', { rows: '3', 'aria-label': 'Notes' })
    notes.value = draft.notes
    notes.addEventListener('input', () => { draft.notes = notes.value })
    const save = h('button', { class: 'primary', type: 'submit' }, row ? 'Save' : 'Add')
    const form = h('form', { class: 'ed' },
      h('label', {}, 'Title', input(draft.title, (v) => { draft.title = v }, { autofocus: '' })),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Fields'), ...fields,
        h('button', { class: 'chip', type: 'button', onclick: () => { draft.fields.push({ id: crypto.randomUUID(), name: '', kind: 'text', value: '' }); draw() } }, '+ Add field')),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Websites'), ...urls,
        h('button', { class: 'chip', type: 'button', onclick: () => { draft.urls.push(''); draw() } }, '+ Add website')),
      ...(draft.type === 'login' ? [h('label', {}, 'One-time code secret', input(draft.totp ?? '', (v) => { draft.totp = v }, { placeholder: 'Base32 secret or otpauth:// link', type: 'password' }))] : []),
      h('label', {}, 'Notes', notes), err, save,
      ...(row ? [confirmDelete
        ? h('div', { class: 'ed-del' }, h('span', {}, 'Delete this item for good?'),
            h('button', { class: 'danger', type: 'button', onclick: del }, 'Delete'), h('button', { class: 'link', type: 'button', onclick: () => { confirmDelete = false; draw() } }, 'Keep'))
        : h('button', { class: 'danger-link', type: 'button', onclick: () => { confirmDelete = true; draw() } }, icon('trash', 14), 'Delete item')] : []))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      save.setAttribute('disabled', '')
      try {
        if (row) await pass.saveItem(vaultId, row.id, draft, row.revision)
        else await pass.createItem(vaultId, draft)
        await render()
      } catch (e) {
        if (await notEnabledInstead()) return
        const m = (e as Error).message
        fail(m, m === CONFLICT_MSG)
        save.removeAttribute('disabled')
      }
    })
    show(h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Cancel'), lockBtn()),
      h('div', { class: 'head' }, tile({ title: draft.title || '?', type: draft.type }, true), h('div', {}, h('h1', {}, row ? 'Edit item' : `New ${TYPE_LABEL[draft.type].toLowerCase()}`))),
      form)
  }
  const del = async () => {
    try { await pass.deleteItem(vaultId, row!.id, row!.revision); await render() }
    catch (e) { if (await notEnabledInstead()) return; const m = (e as Error).message; confirmDelete = false; draw(); fail(m, m === CONFLICT_MSG) }
  }
  draw()
}


export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  const back = () => void go({ ...v, screen: 'list', itemId: undefined })
  if (v.screen === 'new') return newScreen(v.vaultId ?? '', back)
  const r = v.vaultId && v.itemId ? (await pass.items(v.vaultId)).find((x) => x.id === v.itemId) : undefined
  if (r && v.vaultId) editScreen(v.vaultId, r, r.item.type, back); else back()
}
