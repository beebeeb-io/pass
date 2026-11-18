// Attachments on an item: the list embedded in the item view and the add panel (picker, drop, progress, cancel, quota).
import { h, icon, toast } from './dom.ts'
import type { Ctx } from './ctx.ts'
import type { ItemRow } from '../pass.ts'
import type { Attachment } from '../pass/types.ts'
import { t } from '../i18n.ts'

export const MAX_BYTES = 100 * 1024 * 1024
const PREVIEW = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])

export function fmtSize(n: number): string {
  if (n < 1024) return t('attachments.unit.B', { n })
  if (n < 1024 ** 2) return t('attachments.unit.KB', { n: Math.round(n / 1024) })
  if (n < 1024 ** 3) return t('attachments.unit.MB', { n: (n / 1024 ** 2).toFixed(1) })
  return t('attachments.unit.GB', { n: (n / 1024 ** 3).toFixed(2) })
}

const asBlob = (bytes: Uint8Array, mime: string) => new Blob([bytes as BlobPart], { type: mime })

function save(a: Attachment, bytes: Uint8Array) {
  const url = URL.createObjectURL(asBlob(bytes, 'application/octet-stream'))
  const link = h('a', { href: url, download: a.name })
  document.body.append(link)
  link.click()
  link.remove()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
}

function entry(ctx: Ctx, r: ItemRow, a: Attachment, canWrite: boolean): HTMLElement {
  const row = h('div', { class: 'att' })
  const thumb = h('div', { class: 'thumb' })
  thumb.hidden = true
  const err = h('span', { class: 'err', role: 'alert' })
  const ask = h('span', { class: 'att-ask', role: 'alertdialog', 'aria-label': t('attachments.deleteConfirm', { name: a.name }) })
  ask.hidden = true
  const del = h('button', {
    class: 'ib', type: 'button', title: t('attachments.deleteFile', { name: a.name }), 'aria-label': t('attachments.deleteFile', { name: a.name }),
    onclick: () => { err.textContent = ''; del.hidden = true; ask.hidden = false },
  }, icon('trash'))
  // In-page confirm (a native confirm() is blocked or auto-dismissed in embedded and automated browsers).
  ask.append(
    h('span', { class: 't' }, t('attachments.deleteConfirm', { name: a.name })),
    h('button', {
      class: 'danger', type: 'button',
      onclick: async () => {
        try { await ctx.pass.attachDelete(ctx.vault.id, r.id, a.id); toast(t('attachments.deleted')); await ctx.load(); ctx.drawAll() } catch (e) { err.textContent = ctx.fail(e); ask.hidden = true; del.hidden = false }
      },
    }, t('attachments.delete')),
    h('button', { class: 'link', type: 'button', onclick: () => { ask.hidden = true; del.hidden = false } }, t('attachments.cancel')),
  )
  const dl = h('button', {
    class: 'ib', type: 'button', title: t('attachments.downloadFile', { name: a.name }), 'aria-label': t('attachments.downloadFile', { name: a.name }),
    onclick: async () => {
      err.textContent = ''
      try { save(a, await ctx.pass.attachDownload(ctx.vault.id, r.id, a.id)) } catch (e) { err.textContent = ctx.fail(e) }
    },
  }, icon('import'))
  row.append(h('div', { class: 'line' }, icon('note'), h('span', { class: 'name' }, a.name), h('span', { class: 'size' }, fmtSize(a.size)), dl, ...(canWrite ? [del, ask] : [])), thumb, err)
  if (PREVIEW.has(a.mime)) void preview(ctx, r, a, thumb, err)
  return row
}

/** Image preview through a blob URL (CSP allows `blob:` for img). */
async function preview(ctx: Ctx, r: ItemRow, a: Attachment, box: HTMLElement, err: HTMLElement) {
  try {
    const url = URL.createObjectURL(asBlob(await ctx.pass.attachDownload(ctx.vault.id, r.id, a.id), a.mime))
    const img = h('img', { src: url, alt: t('attachments.preview', { name: a.name }) })
    img.addEventListener('load', () => URL.revokeObjectURL(url), { once: true })
    img.addEventListener('error', () => { URL.revokeObjectURL(url); box.hidden = true })
    box.append(img)
    box.hidden = false
  } catch (e) { err.textContent = ctx.fail(e) }
}

export function attachmentsList(ctx: Ctx, row: ItemRow): HTMLElement {
  const canWrite = ctx.vault.role !== 'viewer' && !row.item.trashed
  const list = row.item.attachments ?? []
  return h('section', { class: 'attachments' },
    h('div', { class: 'sec' }, t('attachments.title')),
    ...(list.length ? list.map((a) => entry(ctx, row, a, canWrite)) : (canWrite ? [] : [h('p', { class: 'empty' }, t('attachments.empty'))])),
    ...(canWrite ? [attachmentsPanel(ctx, row)] : []))
}

const isQuota = (e: unknown) => /413|quota|storage/i.test(e instanceof Error ? e.message : String(e))

export function attachmentsPanel(ctx: Ctx, row: ItemRow): HTMLElement {
  const status = h('div', { class: 'status', role: 'status' })
  const meter = h('div', { class: 'meter' })
  const input = h('input', { type: 'file', multiple: true, hidden: true }) as HTMLInputElement
  const zone = h('div', { class: 'drop' })
  let busy = false

  async function drawMeter() {
    try {
      const u = await ctx.pass.usage()
      const pct = u.limit > 0 ? Math.min(100, Math.round((u.used / u.limit) * 100)) : 0
      const bar = h('progress', { max: 100, value: pct, 'aria-label': t('attachments.meterLabel') })
      meter.replaceChildren(bar, h('span', {}, t('attachments.meter', { used: fmtSize(u.used), limit: fmtSize(u.limit) })))
    } catch { meter.replaceChildren() }
  }

  async function add(files: File[]) {
    if (busy) return
    busy = true
    zone.classList.add('busy')
    let ok = false
    for (const f of files) {
      if (f.size > MAX_BYTES) { status.replaceChildren(h('span', { class: 'err' }, t('attachments.tooBig', { name: f.name, max: MAX_BYTES / 1024 / 1024 }))); continue }
      // The wasm upload cannot be interrupted, so cancel means: let the chunk loop finish, then remove what it stored.
      let cancelled = false
      const cancel = h('button', { class: 'btn ghost', type: 'button', onclick: () => { cancelled = true; cancel.disabled = true } }, t('attachments.cancel'))
      status.replaceChildren(h('progress', { 'aria-label': t('attachments.uploading', { name: f.name }) }), h('span', {}, t('attachments.uploading', { name: f.name })), cancel)
      try {
        const bytes = new Uint8Array(await f.arrayBuffer())
        const a = await ctx.pass.attachUpload(ctx.vault.id, row.id, f.name, f.type || 'application/octet-stream', bytes)
        if (cancelled) { await ctx.pass.attachDelete(ctx.vault.id, row.id, a.id); status.replaceChildren(h('span', {}, t('attachments.cancelled'))) } else { ok = true; status.replaceChildren() }
      } catch (e) {
        status.replaceChildren(h('span', { class: 'err', role: 'alert' }, isQuota(e) ? t('attachments.overQuota', { name: f.name }) : t('attachments.failed', { name: f.name, why: ctx.fail(e) })))
      }
    }
    busy = false
    zone.classList.remove('busy')
    void drawMeter()
    if (ok) { toast(t('attachments.added')); await ctx.load(); ctx.drawAll() }
  }

  input.addEventListener('change', () => { const f = [...(input.files ?? [])]; input.value = ''; void add(f) })
  zone.addEventListener('dragover', (e) => { e.preventDefault(); zone.classList.add('over') })
  zone.addEventListener('dragleave', () => zone.classList.remove('over'))
  zone.addEventListener('drop', (e) => { e.preventDefault(); zone.classList.remove('over'); void add([...(e.dataTransfer?.files ?? [])]) })
  zone.append(icon('plus', 14), h('button', { class: 'link', type: 'button', onclick: () => input.click() }, t('attachments.add')), h('span', { class: 'hint' }, t('attachments.drop')), input)
  void drawMeter()
  return h('div', { class: 'attpanel' }, zone, status, meter)
}
