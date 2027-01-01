// Wizard step 7 (Import, optional): the common managers one click away, the way to make the file, and a summary of
// what will be added before anything is added. Reads the file here, previews through PassApi.importPreview and adds through
// PassApi.importCommit (the same import as the app); the file bytes live only in this closure and are dropped after the commit.
import { h, icon } from '../../../ui/src/app/dom.ts'
import { field } from '../../../ui/src/app/ui.ts'
import { travelNow } from '../../../ui/src/app/travel.ts'
import { importSentences, importTally, importTitle, importWaiting, waitingLine, type Tally } from '../../../ui/src/app/import.ts'
import { IMPORT_MAX_BYTES, importErrorKind, needsPassword, sourceName } from '../../../ui/src/app/model.ts'
import type { ImportFormatInfo, ImportPreview, ImportResult, ImportSource, PlanState, Vault } from '../../../ui/src/pass/types.ts'
import { plainError } from '../../../ui/src/app/format.ts'
import { ownVault } from '../../../ui/src/pass/items.ts'
import { PLAN_LINE, planRefusalIn } from '../../../ui/src/pass/plan-state.ts'
import { t } from '../../../ui/src/i18n.ts'
import { planOf } from '../plan.ts'
import type { WizardCtx } from './index.ts'

/** How many sources stand on the first page before "More". */
export const FIRST_TILES = 8
const MORE = 'More'

/** The registry formats of one source (empty when the registry has none). */
export const formatsOfSource = (s: ImportSource, formats: ImportFormatInfo[]): ImportFormatInfo[] =>
  formats.filter((f) => s.formats.includes(f.id))

/** The icon of a source tile: browsers get the globe, KeePass the key, the rest the lock. */
export const tileIcon = (id: string): string =>
  ['chrome', 'edge', 'firefox', 'brave'].includes(id) ? 'globe' : id === 'keepass' ? 'key' : 'lock'

/** The title of the import page: a file that has to be brought over itself says so. */
export const sourceTitle = (s: ImportSource): string =>
  s.id === 'keepass' || s.id === 'beebeeb' ? 'Bring over your ' + s.name + ' file' : 'Get your passwords out of ' + s.name

const extOf = (name: string): string => (name.includes('.') ? name.split('.').pop()!.toLowerCase() : '')

/** The format to read a file with among the picked manager's formats: the one that takes this extension (the guess breaks a tie). */
export function chooseFormat(group: ImportFormatInfo[], name: string, guess: string | null): ImportFormatInfo | undefined {
  if (!group.length) return undefined
  const byExt = group.filter((f) => f.extensions.map((e) => e.toLowerCase()).includes(extOf(name)))
  return byExt.find((f) => f.id === guess) ?? byExt[0] ?? group.find((f) => f.id === guess)
}

/** Another manager's file than the one picked, when the guess knows it: the source it belongs to. */
export function foreignSource(guess: string | null, picked: ImportSource | undefined, sources: ImportSource[]): ImportSource | undefined {
  if (!guess || !picked || picked.formats.includes(guess)) return undefined
  return sources.find((s) => s.formats.includes(guess))
}

/** The rows of the summary, in the frame's order. */
export function summaryRows(p: ImportPreview): [string, number][] {
  const c = p.counts as Record<string, number | undefined>
  const known = ['login', 'note', 'card', 'identity', 'passkey']
  const other = Object.entries(c).filter(([k]) => !known.includes(k)).reduce((a, [, n]) => a + (n ?? 0), 0)
  return [['Logins', c.login ?? 0], ['Notes', c.note ?? 0], ['Cards', c.card ?? 0], ['Identities', c.identity ?? 0], ['Passkeys', c.passkey ?? 0],
    ...(other ? [['Other items', other] as [string, number]] : [])]
}

/** A sentence of this step: shown as it is. Any other error gets the app's sentence for it. */
class Say extends Error {}
const sentence = (e: unknown): string => (e instanceof Say ? e.message : plainError(e))

export function step(w: WizardCtx): HTMLElement {
  const { pass } = w
  let formats: ImportFormatInfo[] = []
  let sources: ImportSource[] = []
  let more = false
  let group: ImportFormatInfo[] = []
  let picked: ImportSource | undefined
  let foreign: ImportSource | undefined
  let plain = false // the file is not encrypted: the delete line is shown
  let bytes: Uint8Array | undefined
  let fileName = ''
  let fmt: ImportFormatInfo | undefined
  let prev: ImportPreview | undefined
  let into: Vault | undefined // where it goes: the first vault of this person, never one that somebody shared
  let busy = false
  let waiting: ReturnType<typeof waitingLine> | undefined // the server's write limit: the import goes on by itself
  let stop = new AbortController()
  let err = ''
  let out: Tally | undefined // what stayed out, or came in without a part, is told before the next step
  let ended: PlanState = 'full'
  let password = ''
  let ask = false // a password file: the left side is its password step
  let wrong = false
  let pwInput: HTMLInputElement | undefined
  const main = h('div', { class: 'wz-split' })
  const failed = (e: unknown) => { if (!err) err = plainError(e); draw() }
  void pass.importFormats().then((f) => { formats = f; draw() }, failed)
  void (pass.importSources ? pass.importSources() : Promise.resolve([])).then((s) => { sources = s; draw() }, failed)
  void planOf(pass).then((p) => { if (p !== 'full') { ended = p; draw() } })

  const forget = () => {
    bytes = undefined; prev = undefined; into = undefined; fmt = undefined; foreign = undefined; fileName = ''
    password = ''; ask = false; wrong = false
  }

  async function load(f: File): Promise<void> {
    if (busy) return
    forget(); err = ''
    const was = { picked, group, plain } // a file that can't be read changes nothing of the page
    if (f.size > IMPORT_MAX_BYTES) { err = 'That file is too large to import here.'; return draw() }
    busy = true; draw()
    try {
      const data = new Uint8Array(await f.arrayBuffer())
      let guess: string | null = null
      try { guess = await pass.guessImportFormat(f.name, data.slice(0, 4096)) } catch { /* the extension decides */ }
      const known = guess ? formats.find((x) => x.id === guess) : undefined
      const other = foreignSource(guess, picked, sources)
      if (other && known) { fmt = known; foreign = other; picked = other }
      else if (picked) fmt = chooseFormat(group, f.name, guess) ?? known ?? undefined
      else fmt = known ?? undefined
      // A file dropped on the first screen names its manager: show that source's steps, so the preview offers Import.
      if (fmt && !picked) picked = sources.find((s) => s.formats.includes(fmt!.id))
      if (picked) group = formatsOfSource(picked, formats)
      if (!fmt) throw new Say('Pass does not recognise this file' + (picked ? ' as a ' + picked.name + ' export.' : '. Pick the manager you are leaving first.'))
      plain = !needsPassword(fmt) // the file decides, not the manager: a KeePass .xml or .csv is readable
      if (needsPassword(fmt)) {
        bytes = data; fileName = f.name; password = ''; wrong = false; ask = true
        busy = false
        draw()
        return
      }
      const p = await pass.importPreview(fmt.id, data)
      const all = await pass.vaults()
      into = ownVault(all)
      if (!into) throw new Say((await travelNow(pass)) ? 'Travel mode is on and hides your vaults. Turn it off in Pass, then import from Settings.'
        : all.length ? 'You have no vault of your own yet. Open Pass to make one, then import from Settings.' : 'Pass found no vault to add to. Open Pass first, then import from Settings.')
      prev = p; bytes = data; fileName = f.name
    } catch (e) { forget(); picked = was.picked; group = was.group; plain = was.plain; err = sentence(e) }
    busy = false; draw()
  }

  /** Opens a password-protected file with the typed password; a wrong one stays at the field. */
  async function openAsk(): Promise<void> {
    if (!bytes || !fmt || busy) return
    if (pwInput) password = pwInput.value
    if (!password) { pwInput?.focus(); return }
    const f = fmt, file = bytes
    busy = true; wrong = false; err = ''
    draw()
    try {
      const p = await (pass.importPreview as (f: string, d: Uint8Array, pw?: string) => Promise<ImportPreview>)(f.id, file, password)
      const all = await pass.vaults()
      into = ownVault(all)
      if (!into) throw new Say((await travelNow(pass)) ? 'Travel mode is on and hides your vaults. Turn it off in Pass, then import from Settings.'
        : all.length ? 'You have no vault of your own yet. Open Pass to make one, then import from Settings.' : 'Pass found no vault to add to. Open Pass first, then import from Settings.')
      prev = p; ask = false; wrong = false; err = ''
    } catch (e) {
      if (e instanceof Say) err = e.message
      else {
        const msg = e instanceof Error ? e.message : String(e)
        if (importErrorKind(msg) === 'wrongpw') { wrong = true; password = ''; err = '' } else err = sentence(e)
      }
    }
    busy = false
    draw()
    if (wrong) pwInput?.focus()
  }

  async function commit(): Promise<void> {
    if (!bytes || !fmt || !prev || !into || busy) return
    const p = prev, vault = into
    busy = true; err = ''; stop = new AbortController(); draw()
    const id = fmt.id, file = bytes, pw = password || undefined
    const commitWithPw = pass.importCommit as (v: string, f: string, d: Uint8Array, p?: string) => Promise<ImportResult>
    try {
      const r = await importWaiting(pass, () => commitWithPw(vault.id, id, file, pw), (left) => {
        const had = !!waiting
        if (!left) waiting = undefined
        else (waiting ??= waitingLine('wz-note')).set(left)
        if (had !== !!waiting) draw()
      }, stop.signal)
      const done = importTally(r.imported, p.skipped, r.failed, r)
      forget(); w.summary.import = !done.imported && ((done.here ?? 0) || (done.updated ?? 0)) ? 'here' : done.imported
      if (!done.out.length && !done.parts.length && done.imported) return w.next()
      out = done
    } catch (e) {
      if ((e as Error).message === 'locked') forget() // behind a lock this page holds no file
      const refused = planRefusalIn((e as Error).message)
      if (refused) { ended = refused; err = PLAN_LINE[refused] } else err = sentence(e)
    }
    waiting = undefined; busy = false; draw()
  }

  function deleteLine(): string { return 'The export file stays untouched.' + (plain ? ' Delete it when everything came in: it is not encrypted.' : '') }

  function draw(): void {
    const note = document.querySelector<HTMLElement>('.wz-resume') // "Close this tab and come back any time" is not so while an import runs
    if (note) note.style.visibility = busy && prev ? 'hidden' : ''
    if (out) {
      const lines = [...out.out, ...out.parts]
      const why = [...new Set(lines.map((f) => f.reason))]
      const go = h('button', { class: 'wz-pbtn', type: 'button', onclick: () => w.next() }, 'Continue')
      main.replaceChildren(
        h('div', { class: 'wz-cl' }, h('div', {},
          h('h1', {}, importTitle(out)),
          h('div', { class: 'wz-lead', role: 'status' }, ...importSentences(out).map((s) => h('div', {}, s))),
          ...why.slice(0, 5).map((r) => {
            const names = lines.filter((f) => f.reason === r).map((f) => f.label || 'No title')
            return h('p', { class: 'wz-note' }, `${names.slice(0, 3).join(', ')}${names.length > 3 ? ` and ${names.length - 3} more` : ''}: ${r}`)
          }),
          ...(why.length > 5 ? [h('p', { class: 'wz-note' }, `And ${why.length - 5} more reasons.`)] : []),
          ...(lines.length && plain ? [h('p', { class: 'wz-why' }, 'Keep the export file until you have checked these. It is not encrypted.')] : []),
          h('div', { class: 'wz-acts' }, go))),
        h('div', { class: 'wz-vis' }))
      return go.focus()
    }
    let askEl: HTMLElement[] = []
    pwInput = undefined
    if (ask) {
      const pw = h('input', { type: 'password', class: 'wz-pw', autocomplete: 'off', 'aria-label': t('import.password.label'), disabled: busy }) as HTMLInputElement
      pw.value = password
      pw.addEventListener('input', () => { password = pw.value })
      pw.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Enter') { e.preventDefault(); password = pw.value; void openAsk() } })
      pwInput = pw
      const fld = field({ label: t('import.password.label'), icon: 'lock', input: pw, error: wrong ? t('import.password.wrong') : undefined })
      askEl = [
        h('h1', {}, t('import.password.title')),
        h('p', { class: 'wz-lead' }, t('import.password.body')),
        fld.el,
        h('button', { class: 'wz-pbtn', type: 'button', disabled: busy, onclick: () => { password = pw.value; void openAsk() } }, t('import.password.open')),
      ]
    }
    const input = h('input', { type: 'file', disabled: busy, 'aria-label': 'Export file' }) as HTMLInputElement
    input.addEventListener('change', () => { const f = input.files?.[0]; if (f) void load(f) })
    const dropField = (text: string, extra = '') => {
      const drop = h('label', { class: 'wz-im-drop' + extra }, icon('upload', 18), text, input)
      drop.addEventListener('dragover', (e) => { e.preventDefault(); drop.classList.add('over') })
      drop.addEventListener('dragleave', () => drop.classList.remove('over'))
      drop.addEventListener('drop', (e) => { e.preventDefault(); drop.classList.remove('over'); const f = (e as DragEvent).dataTransfer?.files?.[0]; if (f) void load(f) })
      return drop
    }
    const pick = (s: ImportSource): void => {
      picked = s; group = formatsOfSource(s, formats); plain = s.plainFile; forget(); err = ''; draw()
    }
    const shown = more ? sources : sources.slice(0, FIRST_TILES)
    const tiles = shown.map((s) => h('button', { class: 'wz-im-tile' + (picked?.id === s.id ? ' on' : ''), type: 'button', disabled: busy,
      'aria-pressed': picked?.id === s.id ? 'true' : 'false', onclick: () => pick(s) }, icon(tileIcon(s.id), 18), s.name))
    const moreTile = !more && sources.length > FIRST_TILES
      ? [h('button', { class: 'wz-im-tile', type: 'button', disabled: busy, onclick: () => { more = true; draw() } }, icon('more', 18), MORE)]
      : []
    const stays = prev?.skipped.filter((s) => !s.kept) ?? []
    const ready = !!prev && prev.total > 0 && !busy
    const side = prev
      ? h('div', { class: 'wz-im-side' },
        h('div', { class: 'wz-im-file' }, h('span', { class: 'ico' }, icon('file', 18)), h('div', {}, h('b', {}, fileName),
          h('small', {}, 'Read on this device. Nothing is uploaded unencrypted.'))),
        h('div', { class: 'wz-im-sum', 'aria-label': 'What will be added' }, ...summaryRows(prev).map(([k, n]) => h('div', {}, k, h('span', {}, String(n))))),
        ...(stays.length ? [h('p', { class: 'wz-why' }, stays.length + ' will be skipped: ' + [...new Set(stays.map((s) => s.reason))].slice(0, 2).join('. ') + '.')] : []))
      : h('div', { class: 'wz-im-side' })
    const notes: HTMLElement[] = []
    if (foreign) notes.push(h('p', { class: 'wz-note', role: 'status' }, `This is a ${foreign.name} file, so Pass reads it as one.`))
    if (waiting) notes.push(waiting.el, h('button', { class: 'wz-ghost', type: 'button', onclick: () => stop.abort() }, t('import.cancel')))
    else if (busy) notes.push(h('p', { class: 'wz-note', role: 'status' }, prev ? 'Importing...' : 'Reading the file...'))
    if (err) notes.push(h('div', { class: 'wz-err', role: 'alert' }, err))
    if (prev && prev.total === 0) notes.push(h('p', { class: 'wz-note', role: 'status' }, 'Nothing to import in this file.'))
    if (ready) notes.push(h('p', { class: 'wz-note' }, `Goes into your vault “${into?.name || 'Vault'}”.`))
    const another = h('button', { class: 'wz-ghost', type: 'button', disabled: busy, onclick: () => {
      if (ask) { bytes = undefined; fileName = ''; ask = false; wrong = false; password = ''; foreign = undefined; fmt = undefined; err = ''; draw() }
      else if (picked) { picked = undefined; group = []; plain = false; forget(); err = ''; draw() }
      else { forget(); w.back() }
    } }, picked && !ask ? 'Another manager' : 'Back')
    const skip = h('button', { class: 'wz-ghost', type: 'button', disabled: busy, onclick: () => { forget(); w.summary.import = 'skipped'; w.skip() } }, 'Skip for now')
    let head: HTMLElement[]
    let body: HTMLElement[] = []
    if (ask) head = askEl
    else if (picked || prev) {
      head = picked
        ? [h('h1', {}, sourceTitle(picked)), h('ol', { class: 'wz-steps' }, ...picked.steps.map((s) => h('li', {}, h('span', {}, s))))]
        : [h('h1', {}, fmt ? fmt.label : 'Import')] // a file format with no source of its own (Credential Exchange)
      if (ended !== 'full') body = [h('p', { class: 'wz-note', role: 'status' }, PLAN_LINE[ended])]
      else if (!prev) {
        body = [
          h('div', { class: 'wz-acts first' }, h('button', { class: 'wz-pbtn', type: 'button', disabled: busy, onclick: () => input.click() }, 'Choose the file')),
          dropField('Or drop it here', ' wz-drop-here'),
          h('p', { class: 'wz-why' }, deleteLine()),
        ]
      } else {
        body = [
          h('p', { class: 'wz-why' }, deleteLine()),
          h('div', { class: 'wz-acts' }, h('button', { class: 'wz-pbtn', type: 'button', disabled: !ready, onclick: () => void commit() }, 'Import')),
        ]
      }
    } else {
      head = [
        h('h1', {}, 'Bring your passwords over.'),
        h('p', { class: 'wz-lead' }, 'Pick the manager you are leaving. Pass reads the export on this device.'),
        ...(ended !== 'full' ? [h('p', { class: 'wz-note', role: 'status' }, PLAN_LINE[ended])]
          : [h('div', { class: 'wz-im-tiles' }, ...tiles, ...moreTile), dropField('Drop an export file here')]),
      ]
      body = [h('p', { class: 'wz-why' }, deleteLine())]
    }
    main.replaceChildren(
      h('div', { class: 'wz-cl' }, h('div', {},
        ...head,
        ...notes,
        ...body,
        h('div', { class: 'wz-acts links' }, another, skip))),
      h('div', { class: 'wz-vis' }, side))
  }
  draw()
  return main
}
