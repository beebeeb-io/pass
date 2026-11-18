import { DEFAULT_GEN } from '../pass.ts'
import type { Field, FieldKind, Item, ItemRow, ItemType } from '../pass.ts'
import { asTrashed, blankItem, CONFLICT_MSG, CUSTOM_KINDS, defaultFieldName, isDirty, moveInList, newField, newSection, normalizeUrl, normTags, NEW_TYPES, prepareItem, TEMPLATES } from '../edit.ts'
import { t } from '../i18n.ts'
import { TYPE_LABEL } from '../list.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, iconBtn, toast } from './dom.ts'
import * as generator from './generator.ts'

type FieldList = { fields: Field[] }
const MASKED: FieldKind[] = ['hidden', 'pin', 'totp']
const KIND_ICON: Record<string, string> = { text: 'note', hidden: 'lock', url: 'login', email: 'identity', phone: 'identity', date: 'clock', totp: 'clock' }
const pad = (n: number) => String(n).padStart(2, '0')

/** Edit an item, or add one. `prefill` is a prefilled new item (e.g. from the generator). Draft rules live in edit.ts. */
export function editPanel(ctx: Ctx, row: ItemRow | undefined, type: ItemType, prefill?: Item): HTMLElement {
  const { pass } = ctx
  const draft: Item = row ? structuredClone(row.item) : prefill ? structuredClone(prefill) : blankItem(type)
  draft.sections ??= []; draft.tags ??= []
  const standard = new Set<string>()
  const markStandard = () => { standard.clear(); for (const [name, kind] of TEMPLATES[draft.type]) { const f = draft.fields.find((x) => x.name === name && x.kind === kind && !standard.has(x.id)); if (f) standard.add(f.id) } }
  markStandard()
  let base = JSON.stringify(draft)
  const dirty = () => isDirty(JSON.parse(base) as Item, draft)
  const shown = new Set<string>()
  let saving = false, confirm: '' | 'leave' | 'trash' | string = '', dialog: { target: FieldList } | { target: FieldList; kind: FieldKind } | undefined, popFor = '', ssh = ''
  let focusId = ''
  const wrap = h('div', { class: 'editor' })
  const err = h('div', { class: 'error', hidden: true, role: 'alert' })
  const live = h('div', { class: 'sr', 'aria-live': 'polite' })
  const showErr = (msg: string) => {
    err.replaceChildren(msg, ...(msg === CONFLICT_MSG ? [h('button', { class: 'link', type: 'button', onclick: async () => { await ctx.load(); if (row) ctx.select(row.id); else ctx.go({ k: 'item' }) } }, t('editor.reload'))] : []))
    err.removeAttribute('hidden')
  }
  const onUnload = (ev: BeforeUnloadEvent) => { if (!wrap.isConnected) window.removeEventListener('beforeunload', onUnload); else if (dirty()) ev.preventDefault() }
  window.addEventListener('beforeunload', onUnload)
  const leave = () => { window.removeEventListener('beforeunload', onUnload); if (row) ctx.select(row.id); else ctx.go({ k: 'item' }) }

  const text = (value: string, on: (v: string) => void, attrs: Record<string, any> = {}) => {
    const i = h('input', { type: 'text', autocomplete: 'off', spellcheck: 'false', ...attrs })
    i.value = value
    i.addEventListener('input', () => on(i.value))
    return i
  }
  const swap = (kind: ItemType) => { const d = blankItem(kind); d.title = draft.title; draft.type = kind; draft.fields = d.fields; markStandard(); ssh = ''; void sshOnOpen(); draw() }

  // SSH item: the key is made on this device when the form opens (PM-07k).
  const sshOnOpen = async () => {
    if (draft.type !== 'ssh' || row) return
    const priv = draft.fields.find((f) => f.kind === 'ssh_private'), pub = draft.fields.find((f) => f.kind === 'ssh_public'), fp = draft.fields.find((f) => f.name === 'Fingerprint')
    if (!priv || priv.value) return
    ssh = 'making'; draw()
    try {
      const k = await pass.sshKeygen(draft.title.trim() || 'beebeeb')
      priv.value = k.private; if (pub) pub.value = k.public; if (fp) fp.value = k.fingerprint
      ssh = 'done'
    } catch (e) { ssh = ''; showErr(ctx.fail(e)) }
    draw()
  }

  // ---- one field row ----
  const valueInput = (f: Field): HTMLElement => {
    const set = (v: string) => { f.value = v }
    const label = f.name || defaultFieldName(f.kind)
    if (f.kind === 'multiline') { const a = h('textarea', { rows: '3', 'aria-label': label }); a.value = f.value; a.addEventListener('input', () => set(a.value)); return a }
    if (f.kind === 'ssh_private' || f.kind === 'ssh_public') { const a = h('textarea', { rows: '3', readonly: true, class: 'mono', 'aria-label': label }); a.value = f.value; return a }
    if (f.kind === 'month') {
      const m = /^(\d{4})-(\d{2})$/.exec(f.value), now = new Date().getFullYear()
      const mo = h('select', { 'aria-label': `${label}: ${t('editor.month')}` }, h('option', { value: '' }, '--'), ...Array.from({ length: 12 }, (_, i) => h('option', { value: pad(i + 1) }, pad(i + 1))))
      const yr = h('select', { 'aria-label': `${label}: ${t('editor.year')}` }, h('option', { value: '' }, '----'), ...Array.from({ length: 21 }, (_, i) => h('option', { value: String(now - 2 + i) }, String(now - 2 + i))))
      if (m) { mo.value = m[2]!; if (![...yr.options].some((o) => o.value === m[1])) yr.append(h('option', { value: m[1]! }, m[1]!)); yr.value = m[1]! }
      const upd = () => set(mo.value && yr.value ? `${yr.value}-${mo.value}` : '')
      mo.addEventListener('change', upd); yr.addEventListener('change', upd)
      return h('div', { class: 'ed-month' }, mo, yr)
    }
    const masked = MASKED.includes(f.kind) && !shown.has(f.id)
    const type = masked ? 'password' : f.kind === 'date' ? 'date' : f.kind === 'email' ? 'email' : f.kind === 'phone' ? 'tel' : 'text'
    return text(f.value, set, { type, 'aria-label': label, 'data-fid': f.id, ...(f.kind === 'pin' ? { inputmode: 'numeric' } : {}) })
  }
  const canGenerate = (f: Field) => f.kind === 'hidden' && /pass/i.test(f.name) && !/key/i.test(f.name)
  const useValue = (f: Field) => (v: string) => { f.value = v; shown.add(f.id); popFor = ''; draw() }
  const popover = (f: Field) => {
    const p = (generator as unknown as { generatorPopover?: (c: Ctx, on: (pw: string) => void) => HTMLElement }).generatorPopover
    if (p) return p(ctx, useValue(f))
    return h('div', { class: 'ed-pop' }, h('button', { class: 'chip', type: 'button', onclick: async () => { try { useValue(f)(await pass.generate(DEFAULT_GEN)) } catch (e) { showErr(ctx.fail(e)) } } }, t('editor.generate')))
  }
  const fieldRow = (f: Field, list: FieldList, n: number): HTMLElement => {
    const custom = !standard.has(f.id)
    const label = f.name || defaultFieldName(f.kind)
    if (confirm === 'f:' + f.id) return h('div', { class: 'ed-field ed-confirm', role: 'alertdialog' }, h('div', { class: 't' }, t('editor.field.removeAsk', { name: label })),
      h('button', { class: 'danger', type: 'button', onclick: () => { list.fields.splice(list.fields.indexOf(f), 1); confirm = ''; draw() } }, t('editor.field.removeOk')),
      h('button', { class: 'link', type: 'button', onclick: () => { confirm = ''; draw() } }, t('editor.field.keep')))
    const move = (to: number) => { moveInList(list.fields, n, to); live.textContent = t('editor.field.moved', { name: label, n: to + 1 }); focusId = 'h:' + f.id; draw() }
    const head = custom
      ? h('div', { class: 'ed-line' },
          (() => { const g = h('button', { class: 'ib grip', type: 'button', draggable: 'true', 'data-fid': 'h:' + f.id, title: t('editor.field.drag', { name: label }), 'aria-label': t('editor.field.drag', { name: label }) }, '⋮⋮')
            g.addEventListener('keydown', (ev) => { if (ev.key === 'ArrowUp' && n > 0) { ev.preventDefault(); move(n - 1) } else if (ev.key === 'ArrowDown' && n < list.fields.length - 1) { ev.preventDefault(); move(n + 1) } })
            g.addEventListener('dragstart', (ev) => { ev.dataTransfer?.setData('text/plain', f.id); ev.dataTransfer && (ev.dataTransfer.effectAllowed = 'move') })
            return g })(),
          text(f.name, (v) => { f.name = v }, { placeholder: t('editor.field.name'), 'aria-label': t('editor.field.rename'), class: 'ed-name' }),
          iconBtn('back', t('editor.field.up', { name: label }), () => move(n - 1)), iconBtn('back', t('editor.field.down', { name: label }), () => move(n + 1)),
          iconBtn('trash', t('editor.field.remove'), () => { confirm = 'f:' + f.id; draw() }))
      : h('div', { class: 'ed-label' }, f.name)
    const masked = MASKED.includes(f.kind)
    const ask = masked || custom ? [h('label', { class: 'ed-hide', title: t('editor.field.askHint') }, (() => { const c = h('input', { type: 'checkbox' }); c.checked = !!f.requestable; c.addEventListener('change', () => { f.requestable = c.checked }); return c })(), t('editor.field.ask'))] : []
    const row2 = h('div', { class: 'ed-line' }, valueInput(f),
      ...(masked ? [iconBtn(shown.has(f.id) ? 'eye-off' : 'eye', shown.has(f.id) ? t('editor.hide') : t('editor.reveal'), () => { shown.has(f.id) ? shown.delete(f.id) : shown.add(f.id); draw() })] : []),
      ...(canGenerate(f) ? [h('button', { class: 'chip gen', type: 'button', 'aria-expanded': String(popFor === f.id), onclick: () => { popFor = popFor === f.id ? '' : f.id; draw() } }, icon('gen', 13), t('editor.generate'))] : []))
    const el = h('div', { class: 'ed-field', 'data-id': f.id }, head, row2, ...(popFor === f.id ? [popover(f)] : []), ...ask)
    el.addEventListener('dragover', (ev) => { if (custom) ev.preventDefault() })
    el.addEventListener('drop', (ev) => { const from = list.fields.findIndex((x) => x.id === ev.dataTransfer?.getData('text/plain')); if (custom && from >= 0) { ev.preventDefault(); const to = list.fields.indexOf(f); if (!standard.has(list.fields[from]!.id)) { focusId = 'h:' + list.fields[from]!.id; moveInList(list.fields, from, to); draw() } } })
    return el
  }

  // ---- add a field (PM-07h) then name it (PM-07p) ----
  const closeDialog = () => { dialog = undefined; draw() }
  const addDialog = (): HTMLElement => {
    const d = dialog!
    const box = h('div', { class: 'ed-dialog', role: 'dialog', 'aria-modal': 'true', 'aria-label': t('editor.add.title') })
    if (!('kind' in d)) {
      box.append(h('div', { class: 'ed-dh' }, h('b', {}, t('editor.add.title')), iconBtn('plus', t('editor.add.close'), closeDialog)),
        h('div', { class: 'ed-kinds' }, ...CUSTOM_KINDS.map((k) => h('button', { class: 'ed-kind', type: 'button', 'data-kind': k, onclick: () => { dialog = { target: d.target, kind: k }; draw() } },
          icon(KIND_ICON[k] ?? 'note', 16), h('span', {}, h('b', {}, t(`editor.kind.${k}`)), h('small', {}, t(`editor.kind.${k}.d`)))))))
    } else {
      const name = text('', () => {}, { placeholder: t('editor.name.ph'), 'aria-label': t('editor.name.title'), autofocus: true })
      const go = () => { const f = newField(d.kind, name.value.trim() || defaultFieldName(d.kind)); d.target.fields.push(f); focusId = f.id; dialog = undefined; draw() }
      name.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') { ev.preventDefault(); go() } })
      box.append(h('div', { class: 'ed-dh' }, h('b', {}, t('editor.name.title')), iconBtn('plus', t('editor.add.close'), closeDialog)), name,
        h('div', { class: 'ed-actions' }, h('button', { class: 'primary', type: 'button', onclick: go }, t('editor.name.ok')), h('button', { class: 'link', type: 'button', onclick: closeDialog }, t('editor.cancel'))))
      queueMicrotask(() => name.focus())
    }
    const back = h('div', { class: 'ed-overlay' }, box)
    back.addEventListener('keydown', (ev) => { if (ev.key === 'Escape') closeDialog() })
    back.addEventListener('click', (ev) => { if (ev.target === back) closeDialog() })
    return back
  }

  const tagsBox = () => {
    const input = text('', () => {}, { placeholder: t('editor.tags.ph'), 'aria-label': t('editor.tags') })
    const add = () => { const v = input.value.replace(/,/g, '').trim(); if (v) { draft.tags = normTags([...draft.tags!, v]); draw() } }
    input.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter' || ev.key === ',') { ev.preventDefault(); add() }
      else if (ev.key === 'Backspace' && !input.value && draft.tags!.length) { draft.tags!.pop(); draw() }
    })
    input.addEventListener('blur', add)
    return h('div', { class: 'ed-tags' }, ...draft.tags!.map((tag) => h('span', { class: 'chip on' }, tag, h('button', { class: 'ed-x', type: 'button', 'aria-label': t('editor.tag.remove', { tag }), onclick: () => { draft.tags = draft.tags!.filter((x) => x !== tag); draw() } }, '×'))), input)
  }

  const draw = () => {
    const stdFields = draft.fields.filter((f) => standard.has(f.id)), custom = draft.fields.filter((f) => !standard.has(f.id))
    const listOf: FieldList = draft
    const rows = (list: FieldList, only: Field[]) => only.map((f) => fieldRow(f, list, list.fields.indexOf(f)))
    const urls = draft.urls.map((u, n) => h('div', { class: 'ed-line' },
      text(u, (v) => { draft.urls[n] = v }, { placeholder: 'https://', 'aria-label': t('editor.website') }),
      iconBtn('trash', t('editor.website.remove'), () => { draft.urls.splice(n, 1); draw() })))
    urls.forEach((l, n) => l.querySelector('input')!.addEventListener('blur', (ev) => { try { const v = normalizeUrl(draft.urls[n]!); if (v !== draft.urls[n]) { draft.urls[n] = v; (ev.target as HTMLInputElement).value = v } } catch { /* shown on save */ } }))
    const notes = h('textarea', { rows: '4', 'aria-label': t('editor.notes'), placeholder: t('editor.notes.ph') })
    notes.value = draft.notes
    notes.addEventListener('input', () => { draft.notes = notes.value })
    const fav = h('input', { type: 'checkbox' }); fav.checked = !!draft.favorite; fav.addEventListener('change', () => { draft.favorite = fav.checked })
    const save = h('button', { class: 'primary', type: 'submit', disabled: saving || undefined }, saving ? t('editor.saving') : t('editor.save'))
    const label = TYPE_LABEL[draft.type]
    const typeRow = row ? [] : [h('div', { class: 'chips ed-types', role: 'group', 'aria-label': t('editor.type.menu') }, ...NEW_TYPES.map((k) =>
      h('button', { class: 'chip' + (draft.type === k ? ' on' : ''), type: 'button', 'aria-pressed': String(draft.type === k), onclick: () => swap(k) }, TYPE_LABEL[k])))]
    const sections = draft.sections!.map((s) => h('div', { class: 'ed-section' },
      confirm === 's:' + s.id
        ? h('div', { class: 'ed-field ed-confirm', role: 'alertdialog' }, h('div', { class: 't' }, t('editor.section.removeAsk', { name: s.name || '…' })),
            h('button', { class: 'danger', type: 'button', onclick: () => { draft.sections = draft.sections!.filter((x) => x !== s); confirm = ''; draw() } }, t('editor.field.removeOk')),
            h('button', { class: 'link', type: 'button', onclick: () => { confirm = ''; draw() } }, t('editor.field.keep')))
        : h('div', { class: 'ed-line' }, text(s.name, (v) => { s.name = v }, { placeholder: t('editor.section.name'), 'aria-label': t('editor.section.name') }), iconBtn('trash', t('editor.section.remove'), () => { confirm = 's:' + s.id; draw() })),
      ...rows(s, s.fields),
      h('button', { class: 'chip', type: 'button', onclick: () => { dialog = { target: s }; draw() } }, '+ ' + t('editor.field.add'))))
    const sshNote = draft.type === 'ssh' && !row ? [h('p', { class: 'sub ed-ssh', 'aria-live': 'polite' }, ssh === 'making' ? t('editor.ssh.making') : ssh === 'done' ? t('editor.ssh.done') : '',
      ...(ssh === 'done' ? [h('button', { class: 'link', type: 'button', onclick: () => { for (const f of draft.fields) if (f.kind === 'ssh_private') f.value = ''; void sshOnOpen() } }, t('editor.ssh.regen'))] : []))] : []
    const leaving = confirm === 'leave'
    const form = h('form', { class: 'ed', novalidate: true }, ...typeRow,
      h('label', {}, t('editor.title'), text(draft.title, (v) => { draft.title = v }, { placeholder: t('editor.title.ph'), autofocus: !row, 'data-fid': 'title' })),
      ...sshNote, ...rows(listOf, stdFields),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, t('editor.website')), ...urls,
        h('button', { class: 'chip', type: 'button', onclick: () => { draft.urls.push(''); draw() } }, '+ ' + t('editor.website.add')), ...(draft.type === 'login' ? [h('p', { class: 'sub' }, t('editor.website.hint'))] : [])),
      ...(draft.type === 'login' || draft.totp ? [h('label', {}, t('editor.totp'), text(draft.totp ?? '', (v) => { draft.totp = v }, { placeholder: t('editor.totp.ph'), type: 'password', 'aria-label': t('editor.totp') }))] : []),
      h('label', {}, t('editor.notes'), notes),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, t('editor.tags')), tagsBox()),
      h('label', { class: 'ed-hide' }, fav, t('editor.favorite')),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, t('editor.fields')), ...rows(listOf, custom),
        h('div', { class: 'ed-line' }, h('button', { class: 'chip', type: 'button', onclick: () => { dialog = { target: listOf }; draw() } }, '+ ' + t('editor.field.add')), h('span', { class: 'sub' }, t('editor.fields.kinds')),
          h('button', { class: 'chip', type: 'button', onclick: () => { draft.sections!.push(newSection()); draw() } }, '+ ' + t('editor.section.add'))),
        ...sections),
      err,
      h('div', { class: 'ed-actions' }, save,
        leaving ? h('span', { class: 'ed-del', role: 'alertdialog' }, t('editor.leave.ask'), h('button', { class: 'danger', type: 'button', onclick: leave }, t('editor.leave.ok')), h('button', { class: 'link', type: 'button', onclick: () => { confirm = ''; draw() } }, t('editor.leave.stay')))
          : h('button', { class: 'link', type: 'button', onclick: () => { if (dirty()) { confirm = 'leave'; draw() } else leave() } }, t('editor.cancel')),
        ...(row ? [confirm === 'trash'
          ? h('span', { class: 'ed-del', role: 'alertdialog' }, t('editor.delete.ask'), h('button', { class: 'danger', type: 'button', onclick: del }, t('editor.delete.ok')), h('button', { class: 'link', type: 'button', onclick: () => { confirm = ''; draw() } }, t('editor.delete.keep')))
          : h('button', { class: 'danger-link', type: 'button', onclick: () => { confirm = 'trash'; draw() } }, icon('trash', 14), t('editor.delete'))] : [])))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      if (saving) return
      err.setAttribute('hidden', '')
      if (draft.type === 'card') { const e = draft.fields.find((f) => f.kind === 'month'); if (e?.value) draft.expires = e.value; else delete draft.expires }
      if (draft.type === 'passport' || draft.type === 'driver_licence') { const e = draft.fields.find((f) => f.name === 'Expires'); if (e?.value) draft.expires = e.value; else delete draft.expires }
      let item: Item
      try { item = prepareItem(draft) } catch (e) { showErr((e as Error).message); return }
      saving = true; save.setAttribute('disabled', ''); save.textContent = t('editor.saving')
      try {
        const id = row ? row.id : await pass.createItem(ctx.vault.id, item)
        if (row) await pass.saveItem(ctx.vault.id, row.id, item, row.revision)
        window.removeEventListener('beforeunload', onUnload)
        toast(t('editor.saved'))
        await ctx.load(); ctx.select(id)
      } catch (e) { saving = false; save.removeAttribute('disabled'); save.textContent = t('editor.save'); showErr((e as Error).message) }
    })
    wrap.replaceChildren(h('h1', {}, row ? t('editor.edit', { type: label }) : t('editor.new', { type: label })), form, live, ...(dialog ? [addDialog()] : []))
    if (focusId) { const el = wrap.querySelector<HTMLElement>(`[data-fid="${CSS.escape(focusId)}"]`); focusId = ''; el?.focus() }
  }
  const del = async () => {
    try {
      await pass.saveItem(ctx.vault.id, row!.id, asTrashed(row!.item), row!.revision)
      window.removeEventListener('beforeunload', onUnload)
      ctx.sel = undefined; await ctx.load(); ctx.go({ k: 'item' }); ctx.drawAll()
    } catch (e) { confirm = ''; draw(); showErr((e as Error).message) }
  }
  draw()
  void sshOnOpen()
  return wrap
}
