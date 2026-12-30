// Attachments on an item: the list embedded in the item view and the add panel (picker, drop, progress, cancel, quota).
import { h, icon, toast } from './dom.ts'
import { confirmDialog, menu } from './ui.ts'
import type { Ctx } from './ctx.ts'
import { mayWrite, type ItemRow } from '../pass.ts'
import type { Attachment } from '../pass/types.ts'
import { t } from '../i18n.ts'
import { emitVaultChanged } from '../pass/live.ts'

export const MAX_BYTES = 100 * 1024 * 1024
const PREVIEW = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB']
/** Steps of 1,000, as the plans are sold: whole B and KB, one decimal from MB up and none for a whole number ("1 TB", "1.5 GB"). */
export function fmtSize(n: number): string {
  let v = n, u = 0
  const shown = () => (u < 2 ? Math.round(v) : Math.round(v * 10) / 10)
  // On the rounded number, so 999,950 bytes is "1 MB" and never "1000 KB".
  while (shown() >= 1000 && u < UNITS.length - 1) { v /= 1000; u++ }
  return t(`attachments.unit.${UNITS[u]}`, { n: shown() })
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

const KIND: Record<string, string[]> = { image: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'heic'], sheet: ['csv', 'xls', 'xlsx', 'ods', 'tsv'] }
function kindIcon(name: string): string {
  const ext = name.split('.').pop()?.toLowerCase() ?? ''
  return Object.keys(KIND).find((k) => KIND[k]!.includes(ext)) ?? 'file'
}

function entry(ctx: Ctx, r: ItemRow, a: Attachment, canWrite: boolean, showImage = true): HTMLElement {
  const vaultId = ctx.vault.id // of this item, also when another vault comes on screen behind the question
  const row = h('div', { class: 'att' })
  const thumb = h('div', { class: 'thumb' })
  thumb.hidden = true
  const err = h('span', { class: 'err', role: 'alert' })
  const download = async () => {
    err.textContent = ''
    try { save(a, await ctx.pass.attachDownload(vaultId, r.id, a.id)) } catch (e) { err.textContent = ctx.fail(e) }
  }
  const remove = async () => {
    err.textContent = ''
    if (!(await confirmDialog({ title: t('attachments.deleteTitle', { name: a.name }), body: t('attachments.deleteBody'), confirm: t('attachments.delete'), danger: true }))) return
    try { await ctx.pass.attachDelete(vaultId, r.id, a.id); toast(t('attachments.deleted')); await ctx.load(); ctx.drawAll() } catch (e) { err.textContent = ctx.fail(e) }
  }
  const dl = h('button', {
    class: 'ghost ib round', type: 'button', title: t('attachments.downloadFile', { name: a.name }), 'aria-label': t('attachments.downloadFile', { name: a.name }),
    onclick: () => { void download() },
  }, icon('import', 14))
  const more = h('button', {
    class: 'ghost ib round', type: 'button', title: t('attachments.more', { name: a.name }), 'aria-label': t('attachments.more', { name: a.name }),
    onclick: () => { menu(more, [[{ label: t('attachments.download'), icon: 'import', run: () => { void download() } }], [{ label: t('attachments.delete'), icon: 'trash', danger: true, run: () => { void remove() } }]], t('attachments.more', { name: a.name })) },
  }, icon('more', 14))
  row.append(h('div', { class: 'line' },
    h('span', { class: 'tile' }, icon(kindIcon(a.name), 14)),
    h('div', { class: 'nm' }, h('span', { class: 'name' }, a.name), h('span', { class: 'size' }, fmtSize(a.size))),
    dl, ...(canWrite ? [more] : [])), thumb, err)
  if (showImage && PREVIEW.has(a.mime)) void preview(ctx, r, a, thumb, err)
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

/** `downloadOnly` (the "Beebeeb Pass" entry): no add, no delete, and no picture shown without being asked for. */
export function attachmentsList(ctx: Ctx, row: ItemRow, downloadOnly = false): HTMLElement {
  const canWrite = !downloadOnly && ctx.vault.role !== 'viewer' && !row.item.trashed && mayWrite(ctx.plan)
  const list = row.item.attachments ?? []
  const total = list.reduce((n, a) => n + a.size, 0)
  const sec = h('section', { class: 'attachments' })
  if (list.length) {
    sec.append(
      h('div', { class: 'att-head' }, h('span', { class: 'ttl' }, t('attachments.title')), h('span', { class: 'cnt' }, t(list.length === 1 ? 'attachments.count.one' : 'attachments.count', { n: list.length, size: fmtSize(total) }))),
      h('div', { class: 'group' }, ...list.map((a) => entry(ctx, row, a, canWrite, !downloadOnly))))
  } else if (!canWrite) sec.append(h('p', { class: 'empty' }, t('attachments.empty')))
  if (canWrite) sec.append(attachmentsPanel(ctx, row, sec, list.length > 0))
  return sec
}

const isQuota = (e: unknown) => /413|quota|storage/i.test(e instanceof Error ? e.message : String(e))

/** The line of an upload that runs, per item: the item view is drawn again meanwhile and takes the same line along. */
const uploads = new Map<string, HTMLElement>()

export function attachmentsPanel(ctx: Ctx, row: ItemRow, dropTarget: HTMLElement, hasFiles: boolean): HTMLElement {
  const vaultId = ctx.vault.id // of this item, also when another vault comes on screen during an upload
  const key = `${vaultId}:${row.id}`
  const status: HTMLElement = uploads.get(key) ?? h('div', { class: 'status', role: 'status' })
  const meter = h('div', { class: 'meter' })
  const input = h('input', { type: 'file', multiple: true, hidden: true }) as HTMLInputElement
  const zone = dropTarget

  async function drawMeter() {
    try {
      const u = await ctx.pass.usage()
      const pct = u.limit > 0 ? Math.min(100, Math.round((u.used / u.limit) * 100)) : 0
      const fill = h('i')
      fill.style.width = pct + '%'
      const bar = h('div', { class: 'bar', role: 'progressbar', 'aria-label': t('attachments.meterLabel'), 'aria-valuenow': String(pct), 'aria-valuemin': '0', 'aria-valuemax': '100' }, fill)
      meter.replaceChildren(h('span', { class: 'cap' }, t('attachments.caption', { used: fmtSize(u.used), limit: fmtSize(u.limit) })), bar)
    } catch { meter.replaceChildren() }
  }

  async function add(files: File[]) {
    if (uploads.has(key)) return
    uploads.set(key, status)
    zone.classList.add('busy')
    const failed: string[] = []
    let ok = false
    for (const f of files) {
      if (f.size > MAX_BYTES) {
        const line = t('attachments.tooBig', { name: f.name, max: MAX_BYTES / 1024 / 1024 })
        failed.push(line)
        status.replaceChildren(h('span', { class: 'err' }, line))
        continue
      }
      // The wasm upload cannot be interrupted, so cancel means: let the chunk loop finish, then remove what it stored.
      let cancelled = false
      const cancel = h('button', { class: 'ghost sm', type: 'button', onclick: () => { cancelled = true; cancel.disabled = true } }, t('attachments.cancel'))
      status.replaceChildren(h('progress', { 'aria-label': t('attachments.uploading', { name: f.name }) }), h('span', {}, t('attachments.uploading', { name: f.name })), cancel)
      try {
        const bytes = new Uint8Array(await f.arrayBuffer())
        const a = await ctx.pass.attachUpload(vaultId, row.id, f.name, f.type || 'application/octet-stream', bytes)
        if (cancelled) { await ctx.pass.attachDelete(vaultId, row.id, a.id); status.replaceChildren(h('span', {}, t('attachments.cancelled'))) } else { ok = true; status.replaceChildren() }
      } catch (e) {
        const line = isQuota(e) ? t('attachments.overQuota', { name: f.name }) : t('attachments.failed', { name: f.name, why: ctx.fail(e) })
        failed.push(line)
        status.replaceChildren(h('span', { class: 'err', role: 'alert' }, line))
      }
    }
    uploads.delete(key) // before the redraw below: the new panel starts with a line of its own
    if (failed.length) status.replaceChildren(h('span', { class: 'err', role: 'alert' }, failed.join(' ')))
    zone.classList.remove('busy')
    void drawMeter()
    if (ok) {
      toast(t('attachments.added'))
      await ctx.load()
      if (document.querySelector('.attpanel')) ctx.drawAll()
      else emitVaultChanged(vaultId) // another page is open: only the list shows it
    }
    // The line is not on the page (any more): say it here. A lock says it on its own screen.
    if (failed.length && (ok || !status.isConnected) && (await ctx.pass.state().catch(() => 'locked')) === 'unlocked') toast(failed.join(' '), 6000)
  }

  input.addEventListener('change', () => { const f = [...(input.files ?? [])]; input.value = ''; void add(f) })
  zone.addEventListener('dragover', (e) => { e.preventDefault(); zone.classList.add('over') })
  zone.addEventListener('dragleave', () => zone.classList.remove('over'))
  zone.addEventListener('drop', (e) => { e.preventDefault(); zone.classList.remove('over'); void add([...(e.dataTransfer?.files ?? [])]) })
  const addBtn = h('button', { class: 'secondary sm add', type: 'button', onclick: () => input.click() }, icon('paperclip', 14), t('attachments.add'))
  void drawMeter()
  return h('div', { class: 'attpanel' }, addBtn, input, status, ...(hasFiles ? [meter] : []))
}
