// Import (PM-40..42b): source -> file -> (password) -> preview + target vault -> result. The file is read on this device,
// parsed and written through PassApi (wasm); the bytes live only in this closure and are dropped after commit.
import { t } from '../i18n.ts'
import type { ImportFormat, ImportFormatInfo, ImportPreview, ImportResult, ImportSource, PassApi } from '../pass.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, toast } from './dom.ts'
import { plainError } from './format.ts'
import { newIn, newVaults } from './plan.ts'
import { callout, field, menu, pill, segmented } from './ui.ts'
import { emitVaultChanged } from '../pass/live.ts'
import { IMPORT_MAX_BYTES, importCounts, importErrorKind, importLine, needsPassword, skippedCsv, sourceName } from './model.ts'

type Step = 'source' | 'file' | 'password' | 'parsing' | 'preview' | 'unsupported' | 'importing' | 'result'
type Line = { label: string; reason: string }
/** What was not new: items that got something from the file, items that were there already, and items the file holds twice. */
export interface More { updated?: number; here?: number; twice?: number }
/** What an import did: how many came in, what stayed out, and what came in without a part of it (a file, a passkey). */
export interface Tally extends More { imported: number; out: Line[]; parts: Line[] }
type Done = Tally & { plain: boolean }

/** `failed` are errors of a save and get a sentence; a line that begins with "not imported:" already is one. */
export function importTally(imported: number, skipped: ImportPreview['skipped'], failed: Line[], more: More = {}): Tally {
  return { imported, updated: more.updated ?? 0, here: more.here ?? 0, twice: more.twice ?? 0, parts: skipped.filter((s) => s.kept),
    out: [...skipped.filter((s) => !s.kept), ...failed.map((f) => ({ label: f.label, reason: f.reason.startsWith('not imported:') ? f.reason : plainError(f.reason) }))] }
}
/** An item that misses two files has two lines and is one item. A line without a title counts by itself. */
const partItems = (parts: Line[]): number => new Set(parts.map((p, i) => p.label || i)).size
/** The sentences of the result, the same in the app and in the set-up of the extension. */
export function importSentences(d: Tally): string[] {
  const say = (key: string, n: number) => t(n === 1 ? `${key}.one` : key, { n })
  const parts = partItems(d.parts)
  const { updated = 0, here = 0, twice = 0 } = d
  return [...(d.imported || !(updated + here) ? [say('import.result.done', d.imported)] : []),
    ...(here ? [say('import.result.here', here)] : []), ...(updated ? [say('import.result.updated', updated)] : []), ...(twice ? [say('import.result.twice', twice)] : []),
    ...(d.out.length ? [say('import.result.out', d.out.length)] : []), ...(parts ? [say('import.result.parts', parts)] : [])]
}
export const importTitle = (d: Tally): string => t(d.out.length ? 'import.result.partial.title' : 'import.result.title')

const pause = (ms: number, stop: AbortSignal) => new Promise<void>((done) => {
  const end = () => { clearTimeout(timer); stop.removeEventListener('abort', end); done() }
  const timer = setTimeout(end, ms)
  stop.addEventListener('abort', end)
})
/** The rest of the import is not there any more, and Pass is open: another import took its place, or the extension's worker started again. */
const orGone = (r: Promise<ImportResult>): Promise<ImportResult> => r.catch((e: unknown) => {
  throw /\bimport_gone\b/.test(msgOf(e)) ? Object.assign(new Error(t('import.err.gone')), { code: 'unreachable' }) : e
})
/** Another own vault could not be read: nothing was added. One sentence for the app and the extension's set-up. */
const otherVault = (e: unknown): never => {
  throw /other_vault_unread/.test(msgOf(e)) ? Object.assign(new Error(t('import.err.otherVault')), { code: 'unreachable' }) : e
}
async function waitOut(pass: PassApi, commit: () => Promise<ImportResult>, onWait: (secondsLeft: number) => void, stop: AbortSignal): Promise<ImportResult> {
  // The rest of an import goes on only while this page is open: the browser asks before the tab closes.
  const stay = (e: Event) => e.preventDefault()
  globalThis.addEventListener?.('beforeunload', stay)
  try {
    let r = await commit().catch(otherVault)
    while (r.wait && r.job) {
      const end = Date.now() + r.wait * 1000 // by the clock, not by counted ticks: a tab in the background ticks late
      for (let ms = end - Date.now(); ms > 0 && !stop.aborted; ms = end - Date.now()) {
        onWait(Math.ceil(ms / 1000))
        await pause(ms % 1000 || 1000, stop)
        // A lock ends the import, and this page then lets go of the file. The question is no activity; it also keeps the extension's worker awake.
        if ((await pass.state().catch(() => 'unlocked')) !== 'unlocked') throw new Error('locked')
      }
      if (stop.aborted) return await orGone(pass.importCancel(r.job))
      onWait(0)
      r = await orGone(pass.importContinue(r.job).catch(otherVault))
    }
    return r
  } finally { globalThis.removeEventListener?.('beforeunload', stay) }
}
/** `commit`, and for as long as the answer asks for a wait (the server takes 300 writes a minute): counts down, then goes on.
 *  `onWait` hears the seconds left once a second, and 0 when the import goes on. `stop` ends it during a wait.
 *  One import at a time in this browser: another tab plans the same new items under ids of its own, and they would come in twice. */
export async function importWaiting(pass: PassApi, commit: () => Promise<ImportResult>, onWait: (secondsLeft: number) => void, stop: AbortSignal): Promise<ImportResult> {
  const locks = (globalThis.navigator as Navigator | undefined)?.locks
  if (!locks) return waitOut(pass, commit, onWait, stop)
  return locks.request('pass-import', { ifAvailable: true }, async (held) => {
    if (!held) throw Object.assign(new Error(t('import.err.other')), { code: 'unreachable' })
    return waitOut(pass, commit, onWait, stop)
  })
}
/** The line of a wait. A screen reader hears it once, when the wait starts; after that only the number changes. */
export function waitingLine(cls: string): { el: HTMLElement; set(secondsLeft: number): void } {
  const [before = '', after = ''] = t('import.waiting').split('{n}')
  const num = document.createTextNode(''), tail = document.createTextNode(after)
  const el = h('p', { class: cls, role: 'status', 'aria-live': 'polite' }, before, num, tail)
  let first = true
  return { el, set(n) {
    if (!first) el.setAttribute('aria-live', 'off')
    first = false
    if (n === 1) { // the singular is a sentence of its own
      el.replaceChildren(t('import.waiting.one'))
      return
    }
    num.data = String(n)
  } }
}

// An import that runs, per unlock: a page that is opened again meanwhile shows it, with its Cancel, and starts no second one.
interface Run { stop: AbortController; line?: ReturnType<typeof waitingLine> | undefined; show?: (() => void) | undefined }
const running = new WeakMap<Ctx, Run>()
// A finished import redraws the whole app (the list changed), which rebuilds this panel: the result is carried over. It holds titles,
// so it belongs to this unlock: after a lock or a sign-out the app has another `ctx`, and nothing of it is shown there.
const carry = new WeakMap<Ctx, Done>()
const msgOf = (e: unknown): string => (e instanceof Error ? e.message : String(e))

/** The sentence for a failure that says nothing about the file (it never reached the parser), else undefined. */
function notTheFile(e: unknown): string | undefined {
  if (msgOf(e) === 'locked') return t('import.err.locked')
  return (e as { code?: unknown } | undefined)?.code === 'unreachable' ? msgOf(e) : undefined
}

export function importPanel(ctx: Ctx): HTMLElement {
  const { pass } = ctx
  let done = carry.get(ctx)
  let run = running.get(ctx)
  let step: Step = run ? 'importing' : done ? 'result' : 'source'
  carry.delete(ctx)
  let formats: ImportFormatInfo[] = []
  let sources: ImportSource[] = [] // how to make an export, per manager (importSources)
  let unread = '' // why the list of sources is not there
  let query = ''
  let format: ImportFormatInfo | undefined
  let variants: ImportFormatInfo[] = []
  let source: ImportSource | undefined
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
  const restart = () => { drop(); format = undefined; source = undefined; err = ''; go('source') }

  const head = (title: string, back?: () => void) => h('div', { class: 'imp-head' }, h('h1', {}, title))
  const backLink = (fn: () => void) => h('button', { class: 'link imp-back', type: 'button', onclick: fn }, '\u2039 ' + t('import.title'))

  type Card = [string, ImportFormatInfo[], ImportSource | undefined]
  // One card per manager, in the order of importSources(); a format of no manager gets a card of its own.
  const groups = (): Card[] => {
    const listed = sources.map((s): Card => [s.name, formats.filter((f) => s.formats.includes(f.id)), s]).filter(([, fs]) => fs.length)
    const rest = formats.filter((f) => !sources.some((s) => s.formats.includes(f.id))).map((f): Card => [sourceName(f.label), [f], undefined])
    return [...listed, ...rest]
  }
  const variantOf = (f: ImportFormatInfo) => /\(([^)]*)\)/.exec(f.label)?.[1] ?? f.label
  const stepsList = (src: ImportSource | undefined, fallbackName = ''): HTMLElement | undefined =>
    src && src.steps.length ? h('ol', { class: 'imp-steps', 'aria-label': src.name || fallbackName }, ...src.steps.map((line) => h('li', {}, line))) : undefined

  const sourceStep = () => {
    const q = query.trim().toLowerCase()
    const list = groups().filter(([n]) => !q || n.toLowerCase().includes(q))
    const search = h('input', { type: 'search', class: 'imp-search', value: query, placeholder: t('import.source.search'), 'aria-label': t('import.source.search') })
    search.addEventListener('input', () => { const at = search.selectionStart; query = search.value; draw(); const next = wrap.querySelector<HTMLInputElement>('.imp-search'); next?.focus(); next?.setSelectionRange(at, at) })
    return [head(t('import.title')), h('p', { class: 'sub' }, t('import.sub')),
      field({ icon: 'search', input: search }).el,
      list.length ? h('ul', { class: 'imp-sources' }, ...list.map(([n, fs, src]) =>
        h('li', {}, h('button', { class: 'imp-src imp-card', type: 'button', 'aria-label': n, onclick: () => { variants = fs; source = src; format = fs[0]; err = ''; go('file') } },
          h('b', {}, n), ...(fs.length > 1 ? [h('small', {}, fs.map(variantOf).join(' \u00b7 '))] : []),
          ...(src ? [stepsList(src, n)!].filter(Boolean) : [])))))
        : unread ? h('div', { class: 'error', role: 'alert' }, unread, ' ', h('button', { class: 'link', type: 'button', onclick: readFormats }, t('shell.retry')))
        : h('p', { class: 'sub' }, t('import.source.none')),
      callout({ tone: 'bad', icon: 'alert', title: t('import.warn.title'), body: t('import.warn.body') })]
  }

  const fileStep = (failed = false) => {
    const f = format!
    const pick = h('input', { type: 'file', class: 'imp-file', accept: variants.flatMap((v) => v.extensions).map((e) => '.' + e).join(','), 'aria-label': t('import.file.label') })
    pick.addEventListener('change', () => { const x = pick.files?.[0]; if (x) void load(x) })
    const name = source?.name ?? sourceName(f.label)
    const message: Node[] = []
    if (failed) {
      const body: (Node | string)[] = [kind === 'encrypted' ? t('import.unsupported.encrypted') : t('import.wrong.body', { source: name })]
      if (guess && kind === 'format') {
        body.push(h('div', { class: 'imp-guess' }, h('button', { class: 'sm', type: 'button', onclick: () => { format = guess; variants = formats.filter((x) => sourceName(x.label) === sourceName(guess!.label)); source = sources.find((s) => s.formats.includes(guess!.id)); guess = undefined; err = ''; void afterPick() } }, t('import.guess.use', { format: sourceName(guess.label) }))))
      }
      message.push(callout({ tone: 'bad', icon: 'alert', title: kind === 'encrypted' ? t('import.unsupported.title') : t('import.wrong.title', { source: name }), body: h('div', {}, ...body) }))
    }
    const variantBar = variants.length > 1 ? [segmented({ label: t('import.variant'), options: variants.map((v) => ({ value: v.id, label: variantOf(v) })), value: f.id,
      onChange: (id) => { format = variants.find((v) => v.id === id)!; draw() } })] : []
    const steps = stepsList(source?.id === 'keepass' && f.id !== 'kdbx' ? undefined : source ?? sources.find((s) => s.formats.includes(f.id)), name)
    const zone = h('label', { class: 'imp-drop' }, icon('upload', 22), h('b', {}, t('import.file.dropTitle')), h('span', { class: 'imp-hint' }, t('import.file.hint')),
        h('span', { class: 'sm imp-choose' }, t('import.file.drop')), pick)
    zone.addEventListener('dragover', (ev) => ev.preventDefault())
    zone.addEventListener('drop', (ev) => { ev.preventDefault(); const x = (ev as DragEvent).dataTransfer?.files?.[0]; if (x) void load(x) })
    return [backLink(restart), head(t('import.file.title', { source: name })), h('p', { class: 'sub' }, t('import.file.sub')), ...message, ...variantBar, ...(steps ? [steps] : []), zone,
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
          p.total === 0 ? t('import.nothing') : t(p.total === 1 ? 'import.commit.short.one' : 'import.commit.short', { n: p.total })))]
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
      : [head(t('import.title')), ...(step === 'importing' && run?.line ? waitingStep(run)
        : [h('p', { class: 'sub imp-busy', role: 'status' }, step === 'parsing' ? t('import.parsing') : t('import.importing'))])]
    wrap.replaceChildren(...body)
    if (step === 'unsupported') (wrap.querySelector<HTMLElement>('.imp-guess button') ?? wrap.querySelector<HTMLElement>('h1'))?.focus()
  }

  const waitingStep = (r: Run) => [r.line!.el, h('button', { class: 'imp-cancel', type: 'button', onclick: () => r.stop.abort() }, t('import.cancel'))]
  /** Once a second during a wait. The page is drawn when a wait starts and when it ends; in between only the number changes. */
  const waited = (r: Run, left: number) => {
    const had = !!r.line
    if (!left) r.line = undefined
    else (r.line ??= waitingLine('sub imp-busy')).set(left)
    if (had !== !!r.line) r.show?.()
  }

  const load = async (f: File) => {
    err = ''
    if (f.size > IMPORT_MAX_BYTES) { err = t('import.file.toobig'); return go('file') } // the reason of the file before it goes
    if (f.size === 0) { err = t('import.file.empty'); return go('file') }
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
    const mine: Run = { stop: new AbortController(), show: draw }
    run = mine; running.set(ctx, mine)
    err = ''; step = 'importing'; draw()
    let r: ImportResult
    try {
      r = await importWaiting(pass, () => (pass.importCommit as (v: string, f: ImportFormat, d: Uint8Array, p?: string) => Promise<ImportResult>)(into, format!.id, bytes!, password || undefined),
        (left) => waited(mine, left), mine.stop.signal)
    } catch (e) {
      running.delete(ctx); run = undefined
      err = notTheFile(e) ?? ctx.fail(e)
      if (!wrap.isConnected && msgOf(e) !== 'locked') toast(t('import.err.away', { line: err }), 6000) // another page is open; a lock says it on its own screen
      const again = !wrap.isConnected && mine.show !== draw && msgOf(e) !== 'locked' // this page was opened again and shows the import: it is drawn anew
      go('preview')
      if (again) ctx.drawAll()
      return
    }
    running.delete(ctx); run = undefined
    drop()
    const end: Done = { ...importTally(r.imported, p.skipped, r.failed, r), plain: !needsPassword(format) }
    carry.set(ctx, end)
    await ctx.load()
    if (!wrap.isConnected) toast(importSentences({ ...end, parts: [] }).join(' '), 6000) // which items miss a part stands on this page, for when it is opened again
    if (wrap.isConnected || !ctx.canLeave) return ctx.drawAll()
    emitVaultChanged(into) // never over an open editor: only the list beside it shows what came in
  }

  // Opened again while an import runs: the page follows it.
  if (run) { const r = run; r.show = () => { if (running.get(ctx) === r) draw() } }
  function readFormats() {
    void Promise.all([pass.importFormats(), pass.importSources()]).then(([f, s]) => { formats = f; sources = s; unread = '' }, (e) => { unread = ctx.fail(e) }).then(() => { if (step === 'source') draw() })
  }
  draw()
  readFormats()
  return wrap
}
