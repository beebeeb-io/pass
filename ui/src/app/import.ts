import type { ImportFormat, ImportPreview, ItemType } from '../pass.ts'
import { GROUP_LABEL } from '../list.ts'
import type { Ctx } from './ctx.ts'
import { h } from './dom.ts'
import { IMPORT_FORMATS, importLine } from './model.ts'

// A finished import redraws the whole app (the list changed), which rebuilds this panel: the result line is carried over.
let carry: { msg: string; isErr: boolean } | undefined

export function importPanel(ctx: Ctx): HTMLElement {
  const { pass } = ctx
  let format: ImportFormat = '1pux'
  let bytes: Uint8Array | undefined
  let preview: ImportPreview | undefined
  let busy = false
  let msg = carry?.msg ?? ''
  let isErr = carry?.isErr ?? false
  carry = undefined
  const wrap = h('div', { class: 'panel' })
  const draw = () => {
    const fmt = h('select', { 'aria-label': 'Format', onchange: (e: Event) => { format = (e.target as HTMLSelectElement).value as ImportFormat; preview = undefined; msg = ''; if (bytes) void check(); else draw() } },
      ...IMPORT_FORMATS.map((f) => h('option', { value: f.id, selected: f.id === format }, f.label)))
    const pick = h('input', { type: 'file', accept: IMPORT_FORMATS.find((f) => f.id === format)!.accept, 'aria-label': 'Export file' })
    pick.addEventListener('change', async () => {
      const file = pick.files?.[0]; preview = undefined; msg = ''
      bytes = file ? new Uint8Array(await file.arrayBuffer()) : undefined
      if (bytes) await check(); else draw()
    })
    const rowsOut = preview ? [
      h('div', { class: 'group imp' }, ...(['login', 'card', 'identity', 'note'] as ItemType[]).map((t) =>
        h('div', { class: 'imp-row' }, h('span', {}, GROUP_LABEL[t]), h('b', {}, String(preview!.counts[t] ?? 0)))),
        h('div', { class: 'imp-row' }, h('span', {}, 'Skipped'), h('b', {}, String(preview.skipped.length)))),
      ...(preview.skipped.length ? [h('details', { class: 'skips' }, h('summary', {}, 'Why were items skipped?'),
        h('ul', {}, ...preview.skipped.slice(0, 50).map((s) => h('li', {}, `${s.label || '(no title)'}: ${s.reason}`))))] : []),
      h('button', { class: 'primary', type: 'button', disabled: busy || preview.total === 0, onclick: () => void commit() }, importLine(preview, ctx.vault.name || 'this vault')),
    ] : []
    wrap.replaceChildren(h('h1', {}, 'Import'),
      h('p', { class: 'sub' }, 'Your file is read on this device and encrypted before it is stored. It is never uploaded as it is.'),
      h('label', {}, 'Format', fmt), h('label', {}, 'Export file', pick),
      ...(msg ? [h('div', { class: isErr ? 'error' : 'okmsg' }, msg)] : []), ...rowsOut)
  }
  const check = async () => {
    try { preview = await pass.importPreview(format, bytes!); msg = '' } catch (e) { preview = undefined; msg = ctx.fail(e); isErr = true }
    draw()
  }
  const commit = async () => {
    busy = true; msg = 'Importing...'; isErr = false; draw()
    try {
      const r = await pass.importCommit(ctx.vault.id, format, bytes!)
      msg = `Imported ${r.imported} item${r.imported === 1 ? '' : 's'}${r.failed.length ? `, ${r.failed.length} failed (${r.failed[0]!.reason})` : ''}.`
      isErr = r.failed.length > 0
      preview = undefined; bytes = undefined
      await ctx.load()
      carry = { msg, isErr }
      return ctx.drawAll()
    } catch (e) { msg = ctx.fail(e); isErr = true }
    busy = false; draw()
  }
  draw()
  return wrap
}
