// Import (PM-40..42b): source -> file -> (password) -> preview + target vault -> result. The file is read on this device,
// parsed and written through PassApi (wasm); the bytes live only in this closure and are dropped after commit.
import { t } from '../i18n.ts'
import type { ImportFormat, ImportFormatInfo, ImportPreview, ImportResult } from '../pass.ts'
import type { Ctx } from './ctx.ts'
import { h, icon } from './dom.ts'
import { plainError } from './format.ts'
import { newIn, newVaults } from './plan.ts'
import { callout, field, menu, pill, segmented } from './ui.ts'
import { IMPORT_MAX_BYTES, importCounts, importErrorKind, importLine, needsPassword, skippedCsv, sourceName } from './model.ts'

type Step = 'source' | 'file' | 'password' | 'parsing' | 'preview' | 'unsupported' | 'importing' | 'result'
type Line = { label: string; reason: string }
/** What an import did: how many came in, what stayed out, and what came in without a part of it (a file, a passkey). */
export interface Tally { imported: number; out: Line[]; parts: Line[] }
type Done = Tally & { plain: boolean }

/** `failed` are errors of a save and get a sentence; a line that begins with "not imported:" already is one. */
export function importTally(imported: number, skipped: ImportPreview['skipped'], failed: Line[]): Tally {
  return { imported, parts: skipped.filter((s) => s.kept),
    out: [...skipped.filter((s) => !s.kept), ...failed.map((f) => ({ label: f.label, reason: f.reason.startsWith('not imported:') ? f.reason : plainError(f.reason) }))] }
}
/** An item that misses two files has two lines and is one item. A line without a title counts by itself. */
const partItems = (parts: Line[]): number => new Set(parts.map((p, i) => p.label || i)).size
/** The sentences of the result, the same in the app and in the set-up of the extension. */
export function importSentences(d: Tally): string[] {
  const say = (key: string, n: number) => t(n === 1 ? `${key}.one` : key, { n })
  const parts = partItems(d.parts)
  return [say('import.result.done', d.imported), ...(d.out.length ? [say('import.result.out', d.out.length)] : []), ...(parts ? [say('import.result.parts', parts)] : [])]
}
export const importTitle = (d: Tally): string => t(d.out.length ? 'import.result.partial.title' : 'import.result.title')

// A finished import redraws the whole app (the list changed), which rebuilds this panel: the result is carried over.
let carry: Done | undefined
const msgOf = (e: unknown): string => (e instanceof Error ? e.message : String(e))

/** The sentence for a failure that says nothing about the file (it never reached the parser), else undefined. */
function notTheFile(e: unknown): string | undefined {
  if (msgOf(e) === 'locked') return t('import.err.locked')
  return (e as { code?: unknown } | undefined)?.code === 'unreachable' ? msgOf(e) : undefined
}

export function importPanel(ctx: Ctx): HTMLElement {
  const { pass } = ctx
  let step: Step = carry ? 'result' : 'source'
  let done = carry
  carry = undefined
  let formats: ImportFormatInfo[] = []
  let unread = '' // why the list of sources is not there
  let query = ''
  let format: ImportFormatInfo | undefined
  let variants: ImportFormatInfo[] = []
  let file: { name: string } | undefined
  let bytes: Uint8Array | undefined
  let password = ''
  let preview: ImportPreview | undefined
  let guess: ImportFormatInfo | undefined
  let err = ''
  let kind: 'encrypted' | 'format' = 'format'
  let vaultId = newIn(ctx)?.id
  const wrap = h('div', { class: 'panel imp-panel' })

  const drop = () => { bytes = undefined; password = ''; file = undefined; preview = undefined; guess = undefined }
  const go = (s: Step) => { step = s; draw() }
  const restart = () => { drop(); format = undefined; err = ''; go('source') }

  const head = (title: string, back?: () => void) => h('div', { class: 'imp-head' }, h('h1', {}, title))
  const backLink = (fn: () => void) => h('button', { class: 'link imp-back', type: 'button', onclick: fn }, '\u2039 ' + t('import.title'))

  const PRIORITY = ['1password', 'bitwarden', 'chrome', 'proton']
  const rank = (n: string) => { const i = PRIORITY.findIndex((p) => n.toLowerCase().startsWith(p)); return i < 0 ? PRIORITY.length : i }
  // One card per manager; the format variants (csv, json, ...) are chosen on the file step.
  const groups = () => {
    const m = new Map<string, ImportFormatInfo[]>()
    for (const f of formats) { const n = sourceName(f.label); m.set(n, [...(m.get(n) ?? []), f]) }
    return [...m.entries()].sort((a, b) => rank(a[0]) - rank(b[0]))
  }
  const variantOf = (f: ImportFormatInfo) => /\(([^)]*)\)/.exec(f.label)?.[1] ?? f.label

  const sourceStep = () => {
    const q = query.trim().toLowerCase()
    const list = groups().filter(([n]) => !q || n.toLowerCase().includes(q))
    const search = h('input', { type: 'search', class: 'imp-search', value: query, placeholder: t('import.source.search'), 'aria-label': t('import.source.search') })
    search.addEventListener('input', () => { query = search.value; draw(); wrap.querySelector<HTMLInputElement>('.imp-search')?.focus() })
    return [head(t('import.title')), h('p', { class: 'sub' }, t('import.sub')),
      field({ icon: 'search', input: search }).el,
      list.length ? h('ul', { class: 'imp-sources' }, ...list.map(([n, fs]) =>
        h('li', {}, h('button', { class: 'imp-src imp-card', type: 'button', 'aria-label': fs.length > 1 ? n : fs[0]!.label, onclick: () => { variants = fs; format = fs[0]; err = ''; go('file') } },
          h('b', {}, n), h('small', {}, fs.length > 1 ? fs.map(variantOf).join(' \u00b7 ') : t('import.how.' + fs[0]!.id))))))
        : unread ? h('div', { class: 'error', role: 'alert' }, unread, ' ', h('button', { class: 'link', type: 'button', onclick: readFormats }, t('shell.retry')))
        : h('p', { class: 'sub' }, t('import.source.none')),
      callout({ tone: 'bad', icon: 'alert', title: t('import.warn.title'), body: t('import.warn.body') })]
  }

  const fileStep = (failed = false) => {
    const f = format!
    const pick = h('input', { type: 'file', class: 'imp-file', accept: f.extensions.map((e) => '.' + e).join(','), 'aria-label': t('import.file.label') })
    pick.addEventListener('change', () => { const x = pick.files?.[0]; if (x) void load(x) })
    const name = sourceName(f.label)
    const message: Node[] = []
    if (failed) {
      const body: (Node | string)[] = [kind === 'encrypted' ? t('import.unsupported.encrypted') : t('import.wrong.body', { source: name })]
      if (guess && kind === 'format') {
        body.push(h('div', { class: 'imp-guess' }, h('button', { class: 'sm', type: 'button', onclick: () => { format = guess; variants = formats.filter((x) => sourceName(x.label) === sourceName(guess!.label)); guess = undefined; err = ''; void afterPick() } }, t('import.guess.use', { format: sourceName(guess.label) }))))
      }
      message.push(callout({ tone: 'bad', icon: 'alert', title: kind === 'encrypted' ? t('import.unsupported.title') : t('import.wrong.title', { source: name }), body: h('div', {}, ...body) }))
    }
    const variantBar = variants.length > 1 ? [segmented({ label: t('import.variant'), options: variants.map((v) => ({ value: v.id, label: variantOf(v) })), value: f.id,
      onChange: (id) => { format = variants.find((v) => v.id === id)!; draw() } })] : []
    const how = h('p', { class: 'sub' }, t('import.how.' + f.id))
    return [backLink(restart), head(t('import.file.title', { source: name })), h('p', { class: 'sub' }, t('import.file.sub')), ...message, ...variantBar, how,
      h('label', { class: 'imp-drop' }, icon('upload', 22), h('b', {}, t('import.file.dropTitle')), h('span', { class: 'imp-hint' }, t('import.file.hint')),
        h('span', { class: 'sm imp-choose' }, t('import.file.drop')), pick),
      ...(!failed && err ? [h('div', { class: 'error', role: 'alert' }, err)] : [])]
  }

  const passwordStep = () => {
    const pw = h('input', { type: 'password', class: 'imp-pw', autocomplete: 'off', 'aria-label': t('import.password.label') })
    const open = () => { password = pw.value; if (password) void parse(); else pw.focus() }
    pw.addEventListener('keydown', (e) => { if (e.key === 'Enter') open() })
    const fld = field({ label: t('import.password.label'), icon: 'lock', input: pw, error: err || undefined })
    return [backLink(restart), head(t('import.password.title')), h('p', { class: 'sub' }, t('import.password.body')), fld.el,
      h('button', { class: 'primary imp-open', type: 'button', onclick: open }, t('import.password.open'))]
  }

  const previewStep = () => {
    const p = preview!
    const vault = ctx.vaults.find((v) => v.id === vaultId) ?? newIn(ctx)
    vaultId = vault?.id // what the page names is where it goes
    const vname = vault ? vault.name || t('vaults.default') : ''
    const choose = h('button', { class: 'sm', type: 'button', 'aria-haspopup': 'menu', disabled: !newVaults(ctx).length, onclick: () => menu(choose, [newVaults(ctx).map((v) => ({ label: v.name, icon: 'lock', run: () => { vaultId = v.id; draw() } }))], t('import.target.vault')) }, t('import.target.choose'))
    const counts = importCounts(p)
    const reasons = new Map<string, number>()
    const { out: stays, parts } = importTally(0, p.skipped, [])
    for (const s of stays) reasons.set(s.reason, (reasons.get(s.reason) ?? 0) + 1)
    const row = (ic: string, title: string, sub: string) => h('div', { class: 'imp-row' }, h('span', { class: 'tile' }, icon(ic, 14)), h('span', { class: 'tx' }, h('b', {}, title), h('small', {}, sub)))
    return [backLink(() => { drop(); err = ''; go('file') }), head(t('import.preview.title')),
      h('p', { class: 'sub' }, t('import.preview.caption', { n: p.total, skip: stays.length }) + ` \u00b7 ${format!.label} \u00b7 ${file?.name ?? ''}`),
      h('div', { class: 'imp-card-box' }, row('check', t('import.preview.ready', { n: p.total }), counts || t('import.nothing')),
        ...[...reasons].map(([r, n]) => row('info', t('import.preview.skip', { n }), r)),
        ...(parts.length ? [row('info', t('import.preview.part', { n: partItems(parts) }), t('import.preview.part.sub'))] : [])),
      ...(p.skipped.length ? [skipList([...stays, ...parts])] : []),
      ...(err ? [h('div', { class: 'error', role: 'alert' }, err)] : []),
      ...(vault && vault.role !== 'owner' ? [callout({ tone: 'warn', icon: 'users', body: t('import.target.shared', { name: vname }) })] : []),
      h('div', { class: 'imp-into' }, h('span', { class: 't-label' }, t('import.target.vault')),
        vault ? pill(vname) : choose,
        h('button', { class: 'primary sm', type: 'button', disabled: p.total === 0 || !vault, 'aria-label': importLine({ ...p, skipped: stays }, vname), onclick: () => void commit() },
          p.total === 0 ? t('import.nothing') : t('import.commit.short', { n: p.total })))]
  }

  const skipList = (rows: { label: string; reason: string }[]) => h('details', { class: 'skips' }, h('summary', {}, t('import.preview.list')),
    h('ul', {}, ...rows.slice(0, 50).map((s) => h('li', {}, `${s.label || t('import.preview.notitle')}: ${s.reason}`)),
      ...(rows.length > 50 ? [h('li', {}, t('import.preview.more', { n: rows.length - 50 }))] : [])))

  const resultStep = () => {
    const d = done!
    const rows = [...d.out, ...d.parts]
    const out: (Node | string)[] = [head(importTitle(d)),
      h('div', { class: rows.length ? 'okmsg' : 'sub', role: 'status' }, h('div', {}, ...importSentences(d).map((s) => h('div', {}, s))))]
    if (rows.length) {
      out.push(skipList(rows))
      const url = URL.createObjectURL(new Blob([skippedCsv(rows)], { type: 'text/csv' }))
      const a = h('a', { class: 'btn', href: url, download: 'skipped-items.csv' }, icon('import'), t('import.result.csv'))
      a.addEventListener('click', () => setTimeout(() => URL.revokeObjectURL(url), 1000))
      out.push(a, h('p', { class: 'sub' }, t('import.result.csv.note')))
    }
    // Only when all of it came in: the file may be the only place that has the rest. And only when it could be read without a password.
    if (!rows.length && d.plain) out.push(h('div', { class: 'imp-remind', role: 'note' }, icon('trash'), h('span', { class: 'tx' }, h('b', {}, t('import.delete.title')), h('small', {}, t('import.delete.body')))))
    out.push(h('button', { class: 'primary', type: 'button', onclick: () => ctx.go({ k: 'item' }) }, t('import.result.view')),
      h('button', { type: 'button', onclick: () => { done = undefined; restart() } }, t('import.result.again')))
    return out
  }

  const draw = () => {
    const body = step === 'source' ? sourceStep() : step === 'file' ? fileStep() : step === 'password' ? passwordStep()
      : step === 'preview' ? previewStep() : step === 'unsupported' ? fileStep(true) : step === 'result' ? resultStep()
      : [head(t('import.title')), h('p', { class: 'sub imp-busy', role: 'status' }, step === 'parsing' ? t('import.parsing') : t('import.importing'))]
    wrap.replaceChildren(...body)
    if (step === 'unsupported') (wrap.querySelector<HTMLElement>('.imp-guess button') ?? wrap.querySelector<HTMLElement>('h1'))?.focus()
  }

  const load = async (f: File) => {
    err = ''
    if (f.size > IMPORT_MAX_BYTES) { err = t('import.file.toobig'); return draw() }
    if (f.size === 0) { err = t('import.file.empty'); return draw() }
    const ext = f.name.split('.').pop()?.toLowerCase() ?? ''
    const m = variants.find((v) => v.extensions.includes(ext))
    if (m && !format!.extensions.includes(ext)) format = m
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
      preview = undefined
      const stopped = notTheFile(e)
      if (stopped) { err = stopped; return go(needsPassword(format) ? 'password' : 'file') }
      err = msgOf(e)
      if (needsPassword(format) && importErrorKind(err) === 'wrongpw') { err = t('import.password.wrong'); return go('password') }
      kind = importErrorKind(err) === 'encrypted' ? 'encrypted' : 'format'
      try { const g = await pass.guessImportFormat(file?.name ?? '', bytes!.slice(0, 4096)); guess = g && g !== format!.id ? formats.find((f) => f.id === g) : undefined } catch { guess = undefined }
      go('unsupported')
    }
  }
  const commit = async () => {
    const p = preview!, into = vaultId
    if (!into) return
    err = ''; step = 'importing'; draw()
    try {
      const r = await (pass.importCommit as (v: string, f: ImportFormat, d: Uint8Array, p?: string) => Promise<ImportResult>)(into, format!.id, bytes!, password || undefined)
      drop()
      carry = { ...importTally(r.imported, p.skipped, r.failed), plain: !needsPassword(format) }
      await ctx.load()
      return ctx.drawAll()
    } catch (e) { err = notTheFile(e) ?? ctx.fail(e); go('preview') }
  }

  function readFormats() {
    void pass.importFormats().then((f) => { formats = f; unread = '' }, (e) => { unread = ctx.fail(e) }).then(() => { if (step === 'source') draw() })
  }
  draw()
  readFormats()
  return wrap
}
