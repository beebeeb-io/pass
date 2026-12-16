// Wizard step 7 (Import, optional): the common managers one click away, a drop zone, and a summary of what will be added before
// anything is added. Reads the file here, previews through PassApi.importPreview and adds through PassApi.importCommit (the same
// import as the app); the file bytes live only in this closure and are dropped after the commit.
import { h, icon } from '../../../ui/src/app/dom.ts'
import { IMPORT_MAX_BYTES, importCounts, sourceName } from '../../../ui/src/app/model.ts'
import type { ImportFormatInfo, ImportPreview } from '../../../ui/src/pass/types.ts'
import { injectCss } from './autofill.ts'
import type { WizardCtx } from './index.ts'

/** The tiles of the frame: [label, icon, prefix of the registry's manager name]. CSV has no manager: the file decides. */
export const TILES: [string, string, string][] = [
  ['1Password', 'lock', '1password'], ['Bitwarden', 'lock', 'bitwarden'], ['LastPass', 'lock', 'lastpass'],
  ['Chrome', 'globe', 'chrome'], ['Firefox', 'globe', 'firefox'], ['Proton Pass', 'lock', 'proton'],
  ['Dashlane', 'lock', 'dashlane'], ['KeePass', 'key', 'keepass'], ['CSV', 'file', ''],
]

/** The registry formats of one manager (empty when the registry has none). */
export const tileFormats = (formats: ImportFormatInfo[], prefix: string): ImportFormatInfo[] =>
  prefix ? formats.filter((f) => sourceName(f.label).toLowerCase().replace(/\s+/g, '').startsWith(prefix)) : []

const extOf = (name: string): string => (name.includes('.') ? name.split('.').pop()!.toLowerCase() : '')

/** The format to read a file with: among the picked manager's formats the one that takes this extension (the guess breaks a tie),
 *  with no manager the guess alone. */
export function chooseFormat(group: ImportFormatInfo[], name: string, guess: string | null): ImportFormatInfo | undefined {
  if (!group.length) return undefined
  const byExt = group.filter((f) => f.extensions.map((e) => e.toLowerCase()).includes(extOf(name)))
  return byExt.find((f) => f.id === guess) ?? byExt[0] ?? group.find((f) => f.id === guess)
}

/** The rows of the summary, in the frame's order. */
export function summaryRows(p: ImportPreview): [string, number][] {
  const c = p.counts as Record<string, number | undefined>
  const known = ['login', 'note', 'card', 'identity', 'passkey']
  const other = Object.entries(c).filter(([k]) => !known.includes(k)).reduce((a, [, n]) => a + (n ?? 0), 0)
  return [['Logins', c.login ?? 0], ['Notes', c.note ?? 0], ['Cards', c.card ?? 0], ['Identities', c.identity ?? 0], ['Passkeys', c.passkey ?? 0],
    ...(other ? [['Other items', other] as [string, number]] : [])]
}

const CSS = `
.wz-im-tiles { display: grid; grid-template-columns: repeat(3, 1fr); gap: 10px; }
.wz-im-tile { height: 76px; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 8px; border: 0; border-radius: var(--r-l); background: var(--surface-lift); box-shadow: var(--elev-card); color: var(--ink); font-size: 14px; font-weight: 600; }
.wz-im-tile svg { color: var(--ink-2); } .wz-im-tile:hover { background: var(--sel); } .wz-im-tile.on { box-shadow: var(--elev-card), 0 0 0 2px var(--jewel); }
.wz-im-drop { margin-top: 12px; height: 76px; display: flex; align-items: center; justify-content: center; gap: 10px; border-radius: var(--r-l); box-shadow: inset 0 0 0 1px var(--hairline); color: var(--ink-3); font-size: 14px; cursor: pointer; position: relative; }
.wz-im-drop.over { box-shadow: inset 0 0 0 2px var(--jewel); color: var(--ink); } .wz-im-drop input { position: absolute; inset: 0; opacity: 0; cursor: pointer; width: 100%; height: 100%; }
.wz-im-side { width: 332px; display: flex; flex-direction: column; gap: 12px; }
.wz-im-file { display: flex; gap: 14px; padding: 16px; border-radius: var(--r-l); background: var(--surface-lift); box-shadow: var(--elev-card); }
.wz-im-file .ico { width: 44px; height: 44px; flex: none; border-radius: var(--r-m); display: grid; place-items: center; background: var(--cp-bg); box-shadow: var(--cp-sh); color: var(--ink-2); }
.wz-im-file b { display: block; font-size: 16px; font-weight: 600; word-break: break-all; } .wz-im-file small { display: block; font-size: 13px; color: var(--ink-3); margin-top: 2px; line-height: 1.4; }
.wz-im-sum { border-radius: var(--r-l); background: var(--surface-lift); box-shadow: var(--elev-card); padding: 0 18px; }
.wz-im-sum div { display: flex; justify-content: space-between; align-items: center; height: 64px; font-size: 15px; font-weight: 600; }
.wz-im-sum div + div { box-shadow: 0 -1px 0 var(--hairline); } .wz-im-sum span { font: 400 13px var(--mono); color: var(--ink-3); }
`

export function step(w: WizardCtx): HTMLElement {
  injectCss('wz-import-css', CSS)
  const { pass } = w
  let formats: ImportFormatInfo[] = []
  let group: ImportFormatInfo[] = []
  let picked = ''
  let bytes: Uint8Array | undefined
  let fileName = ''
  let fmt: ImportFormatInfo | undefined
  let prev: ImportPreview | undefined
  let busy = false
  let err = ''
  const main = h('div', { class: 'wz-split' })
  void pass.importFormats().then((f) => { formats = f }).catch(() => {})

  const forget = () => { bytes = undefined; prev = undefined; fmt = undefined; fileName = '' }

  async function load(f: File): Promise<void> {
    forget(); err = ''
    if (f.size > IMPORT_MAX_BYTES) { err = 'That file is too large to import here.'; return draw() }
    busy = true; draw()
    try {
      const data = new Uint8Array(await f.arrayBuffer())
      let guess: string | null = null
      try { guess = await pass.guessImportFormat(f.name, data.slice(0, 4096)) } catch { /* the extension decides */ }
      const pool = group.length ? group : formats
      fmt = chooseFormat(pool, f.name, guess) ?? (guess ? formats.find((x) => x.id === guess) : undefined)
      if (!fmt) throw new Error('Pass does not recognise this file' + (picked ? ' as a ' + picked + ' export.' : '. Pick the manager you are leaving first.'))
      prev = await pass.importPreview(fmt.id, data)
      bytes = data; fileName = f.name
    } catch (e) { forget(); err = (e as Error).message || 'Pass could not read that file.' }
    busy = false; draw()
  }

  async function commit(): Promise<void> {
    if (!bytes || !fmt || busy) return
    busy = true; err = ''; draw()
    try {
      const vault = (await pass.vaults())[0]
      if (!vault) throw new Error('No vault to add to.')
      const r = await pass.importCommit(vault.id, fmt.id, bytes)
      forget(); w.summary.import = r.imported
      return w.next()
    } catch (e) { err = (e as Error).message || 'The import did not finish.' }
    busy = false; draw()
  }

  function draw(): void {
    const tiles = TILES.map(([label, ic, prefix]) => h('button', { class: 'wz-im-tile' + (picked === label ? ' on' : ''), type: 'button', 'aria-pressed': picked === label ? 'true' : 'false',
      onclick: () => { picked = label; group = tileFormats(formats, prefix); forget(); err = ''; draw(); input.click() } }, icon(ic, 18), label))
    const input = h('input', { type: 'file', 'aria-label': 'Export file' }) as HTMLInputElement
    input.addEventListener('change', () => { const f = input.files?.[0]; if (f) void load(f) })
    const drop = h('label', { class: 'wz-im-drop' }, icon('upload', 18), 'Drop an export file here', input)
    drop.addEventListener('dragover', (e) => { e.preventDefault(); drop.classList.add('over') })
    drop.addEventListener('dragleave', () => drop.classList.remove('over'))
    drop.addEventListener('drop', (e) => { e.preventDefault(); drop.classList.remove('over'); const f = (e as DragEvent).dataTransfer?.files?.[0]; if (f) void load(f) })
    const ready = !!prev && prev.total > 0 && !busy
    const side = prev
      ? h('div', { class: 'wz-im-side' },
        h('div', { class: 'wz-im-file' }, h('span', { class: 'ico' }, icon('file', 18)), h('div', {}, h('b', {}, fileName),
          h('small', {}, 'Read on this device. Nothing is uploaded unencrypted.'))),
        h('div', { class: 'wz-im-sum', 'aria-label': 'What will be added' }, ...summaryRows(prev).map(([k, n]) => h('div', {}, k, h('span', {}, String(n))))),
        ...(prev.skipped.length ? [h('p', { class: 'wz-why' }, prev.skipped.length + ' will be skipped: ' + [...new Set(prev.skipped.map((s) => s.reason))].slice(0, 2).join('; ') + '.')] : []))
      : h('div', { class: 'wz-im-side' })
    main.replaceChildren(
      h('div', { class: 'wz-cl' }, h('div', {},
        h('h1', {}, 'Bring your passwords over.'),
        h('p', { class: 'wz-lead' }, 'Pick the manager you are leaving. Pass reads the export on this device.'),
        h('div', { class: 'wz-im-tiles' }, ...tiles), drop,
        ...(busy ? [h('p', { class: 'wz-note', role: 'status' }, prev ? 'Importing...' : 'Reading the file...')] : []),
        ...(err ? [h('div', { class: 'wz-err', role: 'alert' }, err)] : []),
        ...(prev && prev.total === 0 ? [h('p', { class: 'wz-note', role: 'status' }, 'Nothing new in this file.')] : []),
        h('p', { class: 'wz-why' }, 'Duplicates are skipped and the export file stays untouched. Delete it afterwards: it is not encrypted.'),
        h('div', { class: 'wz-acts' },
          h('button', { class: 'wz-pbtn', type: 'button', disabled: !ready, onclick: () => void commit() }, 'Import'),
          h('button', { class: 'wz-ghost', type: 'button', onclick: () => { forget(); w.summary.import = 'skipped'; w.skip() } }, 'Skip for now'),
          h('button', { class: 'wz-ghost', type: 'button', onclick: () => { forget(); w.back() } }, 'Back')))),
      h('div', { class: 'wz-vis' }, side))
  }
  draw()
  return main
}
