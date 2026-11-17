import { DEFAULT_GEN } from '../pass.ts'
import type { Item, ItemRow, ItemType } from '../pass.ts'
import { blankItem, CONFLICT_MSG } from '../edit.ts'
import { TYPE_LABEL } from '../list.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, iconBtn } from './dom.ts'

/** Edit an item, or add one. `draft` is a prefilled new item (e.g. from the generator). Draft rules live in edit.ts. */
export function editPanel(ctx: Ctx, row: ItemRow | undefined, type: ItemType, prefill?: Item): HTMLElement {
  const { pass } = ctx
  const draft: Item = row ? structuredClone(row.item) : prefill ? structuredClone(prefill) : blankItem(type)
  const shownPw = new Set<string>()
  let confirmDelete = false
  const wrap = h('div', { class: 'editor' })
  const err = h('div', { class: 'error', hidden: true })
  const showErr = (msg: string) => {
    err.replaceChildren(msg, ...(msg === CONFLICT_MSG ? [h('button', { class: 'link', type: 'button', onclick: async () => { await ctx.load(); if (row) ctx.select(row.id); else ctx.go({ k: 'item' }) } }, 'Reload')] : []))
    err.removeAttribute('hidden')
  }
  const input = (value: string, on: (v: string) => void, attrs: Record<string, any> = {}) => {
    const i = h('input', { type: 'text', value, autocomplete: 'off', spellcheck: 'false', ...attrs })
    i.addEventListener('input', () => on(i.value))
    return i
  }
  const draw = () => {
    const fields = draft.fields.map((f, n) => h('div', { class: 'ed-field' },
      h('div', { class: 'ed-line' }, input(f.name, (v) => { f.name = v }, { placeholder: 'Name', 'aria-label': 'Field name' }),
        iconBtn('trash', 'Remove field', () => { draft.fields.splice(n, 1); draw() })),
      h('div', { class: 'ed-line' },
        input(f.value, (v) => { f.value = v }, { placeholder: 'Value', 'aria-label': `${f.name || 'Field'} value`, type: f.kind === 'hidden' && !shownPw.has(f.id) ? 'password' : 'text' }),
        ...(f.kind === 'hidden' ? [iconBtn(shownPw.has(f.id) ? 'eye-off' : 'eye', shownPw.has(f.id) ? 'Hide' : 'Reveal', () => { shownPw.has(f.id) ? shownPw.delete(f.id) : shownPw.add(f.id); draw() })] : []),
        ...(f.kind === 'hidden' && /pass/i.test(f.name) ? [iconBtn('gen', 'Generate password', async () => { try { f.value = await pass.generate(DEFAULT_GEN); shownPw.add(f.id); draw() } catch (e) { showErr(ctx.fail(e)) } })] : []),
        h('label', { class: 'ed-hide' }, (() => { const c = h('input', { type: 'checkbox' }); c.checked = f.kind === 'hidden'; c.addEventListener('change', () => { f.kind = c.checked ? 'hidden' : 'text'; draw() }); return c })(), 'Hidden'))))
    const urls = draft.urls.map((u, n) => h('div', { class: 'ed-line' },
      input(u, (v) => { draft.urls[n] = v }, { placeholder: 'https://example.com', 'aria-label': 'Website' }),
      iconBtn('trash', 'Remove website', () => { draft.urls.splice(n, 1); draw() })))
    const notes = h('textarea', { rows: '4', 'aria-label': 'Notes' })
    notes.value = draft.notes
    notes.addEventListener('input', () => { draft.notes = notes.value })
    const save = h('button', { class: 'primary', type: 'submit' }, row ? 'Save' : 'Add')
    const typeRow = row ? [] : [h('div', { class: 'chips' }, ...(['login', 'card', 'identity', 'note'] as ItemType[]).map((t) =>
      h('button', { class: 'chip' + (draft.type === t ? ' on' : ''), type: 'button', onclick: () => { const d = blankItem(t); d.title = draft.title; Object.assign(draft, d); draw() } }, TYPE_LABEL[t])))]
    const form = h('form', { class: 'ed' }, ...typeRow,
      h('label', {}, 'Title', input(draft.title, (v) => { draft.title = v }, { autofocus: true })),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Fields'), ...fields,
        h('button', { class: 'chip', type: 'button', onclick: () => { draft.fields.push({ id: crypto.randomUUID(), name: '', kind: 'text', value: '' }); draw() } }, '+ Add field')),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Websites'), ...urls,
        h('button', { class: 'chip', type: 'button', onclick: () => { draft.urls.push(''); draw() } }, '+ Add website')),
      ...(draft.type === 'login' ? [h('label', {}, 'One-time code secret', input(draft.totp ?? '', (v) => { draft.totp = v }, { placeholder: 'Base32 secret or otpauth:// link', type: 'password' }))] : []),
      h('label', {}, 'Notes', notes), err,
      h('div', { class: 'ed-actions' }, save, h('button', { class: 'link', type: 'button', onclick: () => ctx.go({ k: 'item' }) }, 'Cancel'),
        ...(row ? [confirmDelete
          ? h('span', { class: 'ed-del' }, 'Delete this item for good?', h('button', { class: 'danger', type: 'button', onclick: del }, 'Delete'),
              h('button', { class: 'link', type: 'button', onclick: () => { confirmDelete = false; draw() } }, 'Keep'))
          : h('button', { class: 'danger-link', type: 'button', onclick: () => { confirmDelete = true; draw() } }, icon('trash', 14), 'Delete item')] : [])))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      save.setAttribute('disabled', '')
      try {
        const id = row ? row.id : await pass.createItem(ctx.vault.id, draft)
        if (row) await pass.saveItem(ctx.vault.id, row.id, draft, row.revision)
        await ctx.load(); ctx.select(id)
      } catch (e) { showErr((e as Error).message); save.removeAttribute('disabled') }
    })
    wrap.replaceChildren(h('h1', {}, row ? 'Edit item' : 'New item'), form)
  }
  const del = async () => {
    try { await pass.deleteItem(ctx.vault.id, row!.id, row!.revision); ctx.sel = undefined; await ctx.load(); ctx.go({ k: 'item' }); ctx.drawAll() }
    catch (e) { confirmDelete = false; draw(); showErr((e as Error).message) }
  }
  draw()
  return wrap
}
