// Import (PM-40..42b): source -> file -> (password) -> preview + target vault -> result. The file is read on this device,
// parsed and written through PassApi (wasm); the bytes live only in this closure and are dropped after commit.
import { t } from '../i18n.ts'
import { GROUP_LABEL } from '../list.ts'
import type { ImportFormat, ImportFormatInfo, ImportPreview, ImportResult, ItemType } from '../pass.ts'
import type { Ctx } from './ctx.ts'
import { h, icon } from './dom.ts'
import { IMPORT_MAX_BYTES, importErrorKind, importLine, needsPassword, skippedCsv, sourceName } from './model.ts'

type Step = 'source' | 'file' | 'password' | 'parsing' | 'preview' | 'unsupported' | 'importing' | 'result'
type Done = { imported: number; total: number; skipped: { label: string; reason: string }[]; failed: boolean }

// A finished import redraws the whole app (the list changed), which rebuilds this panel: the result is carried over.
let carry: Done | undefined
const msgOf = (e: unknown): string => (e instanceof Error ? e.message : String(e))

export function importPanel(ctx: Ctx): HTMLElement {
  const { pass } = ctx
  let step: Step = carry ? 'result' : 'source'
  let done = carry
  carry = undefined
  let formats: ImportFormatInfo[] = []
  let query = ''
  let format: ImportFormatInfo | undefined
  let file: { name: string } | undefined
  let bytes: Uint8Array | undefined
  let password = ''
  let preview: ImportPreview | undefined
  let guess: ImportFormatInfo | undefined
  let err = ''
  let kind: 'encrypted' | 'format' = 'format'
  let vaultId = ctx.vault.id
  const wrap = h('div', { class: 'panel imp-panel' })

  const drop = () => { bytes = undefined; password = ''; file = undefined; preview = undefined; guess = undefined }
  const go = (s: Step) => { step = s; draw() }
  const restart = () => { drop(); format = undefined; err = ''; go('source') }

  const head = (title: string, back?: () => void) => h('div', { class: 'imp-head' },
    ...(back ? [h('button', { class: 'ib', type: 'button', 'aria-label': t('import.back'), onclick: back }, icon('back'))] : []),
    h('h1', {}, title))

  const sourceStep = () => {
    const q = query.trim().toLowerCase()
    const list = formats.filter((f) => !q || f.label.toLowerCase().includes(q))
    const search = h('input', { type: 'search', class: 'imp-search', value: query, placeholder: t('import.source.search'), 'aria-label': t('import.source.search') })
    search.addEventListener('input', () => { query = search.value; draw(); wrap.querySelector<HTMLInputElement>('.imp-search')?.focus() })
    return [head(t('import.title')), h('p', { class: 'sub' }, t('import.sub')), h('h2', {}, t('import.source.title')), search,
      list.length ? h('ul', { class: 'group imp-sources' }, ...list.map((f) =>
        h('li', {}, h('button', { class: 'imp-src', type: 'button', 'aria-label': f.label, onclick: () => { format = f; err = ''; go('file') } },
          h('span', { class: 'tx' }, sourceName(f.label), h('small', {}, f.label), h('small', { class: 'how' }, t('import.how.' + f.id)))))))
        : h('p', { class: 'sub' }, t('import.source.none'))]
  }

  const fileStep = () => {
    const f = format!
    const pick = h('input', { type: 'file', class: 'imp-file', accept: f.extensions.map((e) => '.' + e).join(','), 'aria-label': t('import.file.label') })
    pick.addEventListener('change', () => { const x = pick.files?.[0]; if (x) void load(x) })
    return [head(f.label, restart), h('p', { class: 'sub' }, t('import.how.' + f.id)),
      h('label', { class: 'imp-drop' }, icon('import', 22), h('span', {}, t('import.file.drop')), h('small', {}, t('import.file.hint')), pick),
      ...(err ? [h('div', { class: 'error', role: 'alert' }, err)] : [])]
  }

  const passwordStep = () => {
    const pw = h('input', { type: 'password', class: 'imp-pw', autocomplete: 'off', 'aria-label': t('import.password.label') })
    const open = () => { password = pw.value; if (password) void parse() }
    pw.addEventListener('keydown', (e) => { if (e.key === 'Enter') open() })
    return [head(t('import.password.title'), restart), h('p', { class: 'sub' }, t('import.password.body')),
      h('label', {}, t('import.password.label'), pw),
      ...(err ? [h('div', { class: 'error', role: 'alert' }, err)] : []),
      h('button', { class: 'primary', type: 'button', onclick: open }, t('import.password.open'))]
  }

  const previewStep = () => {
    const p = preview!
    const target = h('select', { 'aria-label': t('import.target.label'), onchange: (e: Event) => { vaultId = (e.target as HTMLSelectElement).value } },
      ...ctx.vaults.map((v) => h('option', { value: v.id, selected: v.id === vaultId }, v.name || t('vaults.default'))))
    const vault = ctx.vaults.find((v) => v.id === vaultId) ?? ctx.vault
    return [head(t('import.preview.title'), () => { drop(); go('file') }),
      h('p', { class: 'sub' }, `${format!.label} · ${file?.name ?? ''}`),
      h('div', { class: 'group imp' }, ...(['login', 'card', 'identity', 'note'] as ItemType[]).map((k) =>
        h('div', { class: 'imp-row' }, h('span', {}, GROUP_LABEL[k]), h('b', {}, String(p.counts[k] ?? 0)))),
        h('div', { class: 'imp-row' }, h('span', {}, t('import.preview.skipped')), h('b', {}, String(p.skipped.length)))),
      ...(p.skipped.length ? [skipList(p.skipped)] : []),
      ...(ctx.vaults.length > 1 ? [h('label', {}, t('import.target.label'), target)] : []),
      h('button', { class: 'primary', type: 'button', disabled: p.total === 0, onclick: () => void commit() }, importLine(p, vault.name || t('vaults.default')))]
  }

  const skipList = (rows: { label: string; reason: string }[]) => h('details', { class: 'skips' }, h('summary', {}, t('import.preview.why')),
    h('ul', {}, ...rows.slice(0, 50).map((s) => h('li', {}, `${s.label || t('import.preview.notitle')}: ${s.reason}`)),
      ...(rows.length > 50 ? [h('li', {}, t('import.preview.more', { n: rows.length - 50 }))] : [])))

  const unsupportedStep = () => [head(t('import.unsupported.title'), restart),
    h('div', { class: 'error', role: 'alert' }, kind === 'encrypted' ? t('import.unsupported.encrypted') : t('import.unsupported.unknown')),
    h('p', { class: 'sub' }, `${format?.label ?? ''} · ${file?.name ?? ''}`),
    ...(err && kind === 'format' ? [h('p', { class: 'sub' }, t('import.wrong.title', { format: format?.label ?? '' }) + ': ' + err)] : []),
    ...(guess ? [h('div', { class: 'okmsg' }, t('import.guess', { format: guess.label }),
      h('button', { class: 'primary', type: 'button', onclick: () => { format = guess; guess = undefined; err = ''; void afterPick() } }, t('import.guess.use', { format: guess.label })))] : []),
    h('button', { type: 'button', onclick: restart }, t('import.another'))]

  const resultStep = () => {
    const d = done!
    const partial = d.skipped.length > 0 || d.failed
    const out: (Node | string)[] = [head(partial ? t('import.result.partial.title') : t('import.result.title')),
      h(partial ? 'div' : 'p', { class: partial ? 'okmsg' : 'sub', role: 'status' },
        partial ? t('import.result.partial', { n: d.imported, total: d.total, skip: d.skipped.length })
          : d.imported === 1 ? t('import.result.done.one') : t('import.result.done', { n: d.imported }))]
    if (d.skipped.length) {
      out.push(skipList(d.skipped))
      const url = URL.createObjectURL(new Blob([skippedCsv(d.skipped)], { type: 'text/csv' }))
      const a = h('a', { class: 'btn', href: url, download: 'skipped-items.csv' }, icon('import'), t('import.result.csv'))
      a.addEventListener('click', () => setTimeout(() => URL.revokeObjectURL(url), 1000))
      out.push(a, h('p', { class: 'sub' }, t('import.result.csv.note')))
    }
    out.push(h('div', { class: 'imp-remind', role: 'note' }, icon('trash'), h('span', { class: 'tx' }, h('b', {}, t('import.delete.title')), h('small', {}, t('import.delete.body')))),
      h('button', { class: 'primary', type: 'button', onclick: () => ctx.go({ k: 'item' }) }, t('import.result.view')),
      h('button', { type: 'button', onclick: () => { done = undefined; restart() } }, t('import.result.again')))
    return out
  }

  const draw = () => {
    const body = step === 'source' ? sourceStep() : step === 'file' ? fileStep() : step === 'password' ? passwordStep()
      : step === 'preview' ? previewStep() : step === 'unsupported' ? unsupportedStep() : step === 'result' ? resultStep()
      : [head(t('import.title')), h('p', { class: 'sub imp-busy', role: 'status' }, step === 'parsing' ? t('import.parsing') : t('import.importing'))]
    wrap.replaceChildren(...body)
  }

  const load = async (f: File) => {
    err = ''
    if (f.size > IMPORT_MAX_BYTES) { err = t('import.file.toobig'); return draw() }
    if (f.size === 0) { err = t('import.file.empty'); return draw() }
    file = { name: f.name }; step = 'parsing'; draw()
    try { bytes = new Uint8Array(await f.arrayBuffer()) } catch (e) { err = msgOf(e); return go('file') }
    await afterPick()
  }
  const afterPick = async () => {
    if (needsPassword(format)) { password = ''; return go('password') }
    await parse()
  }
  const parse = async () => {
    step = 'parsing'; draw()
    try {
      preview = await (pass.importPreview as (f: ImportFormat, d: Uint8Array, p?: string) => Promise<ImportPreview>)(format!.id, bytes!, password || undefined)
      err = ''; go('preview')
    } catch (e) {
      err = msgOf(e); preview = undefined
      if (needsPassword(format) && importErrorKind(err) === 'wrongpw') { err = t('import.password.wrong'); return go('password') }
      kind = importErrorKind(err) === 'encrypted' ? 'encrypted' : 'format'
      try { const g = await pass.guessImportFormat(file?.name ?? '', bytes!.slice(0, 4096)); guess = g && g !== format!.id ? formats.find((f) => f.id === g) : undefined } catch { guess = undefined }
      go('unsupported')
    }
  }
  const commit = async () => {
    const p = preview!
    step = 'importing'; draw()
    try {
      const r = await (pass.importCommit as (v: string, f: ImportFormat, d: Uint8Array, p?: string) => Promise<ImportResult>)(vaultId, format!.id, bytes!, password || undefined)
      drop()
      carry = { imported: r.imported, total: p.total, skipped: [...p.skipped, ...r.failed], failed: r.failed.length > 0 }
      await ctx.load()
      return ctx.drawAll()
    } catch (e) { err = ctx.fail(e); go('preview') }
  }

  draw()
  void pass.importFormats().then((f) => { formats = f; if (step === 'source') draw() }, (e) => { err = ctx.fail(e) })
  return wrap
}
