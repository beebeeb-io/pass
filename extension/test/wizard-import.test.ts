import { expect, test } from 'bun:test'
import { FIRST_TILES, chooseFormat, formatsOfSource, foreignSource, sourceTitle, step, summaryRows } from '../src/wizard/import.ts'
import { ROWS, summaryLine, withSwitch } from '../src/wizard/autofill.ts'
import { importSentences, importTally, importTitle, importWaiting } from '../../ui/src/app/import.ts'
import { en } from '../../ui/src/i18n/import.ts'
import { AUTOFILL_DEFAULT } from '../../ui/src/pass/settings.ts'

const F = [
  { id: 'bitwarden-csv', label: 'Bitwarden (CSV)', extensions: ['csv'] }, { id: 'bitwarden-json', label: 'Bitwarden (JSON)', extensions: ['json'] },
  { id: '1pux', label: '1Password (1pux)', extensions: ['1pux'] }, { id: '1password-csv', label: '1Password (CSV)', extensions: ['csv'] },
  { id: 'proton-csv', label: 'Proton Pass (CSV)', extensions: ['csv'] },
]

test('a source finds its manager formats; the file extension picks the variant', () => {
  const S = (id: string, name: string, formats: string[]) => ({ id, name, formats, steps: [], computer: true, plainFile: true })
  const bwS = S('bitwarden', 'Bitwarden', ['bitwarden-csv', 'bitwarden-json']), prS = S('proton-pass', 'Proton Pass', ['proton-csv'])
  const ffS = S('firefox', 'Firefox', ['firefox-csv']), opS = S('1password', '1Password', ['1pux', '1password-csv'])
  expect(FIRST_TILES).toBe(8)
  expect(formatsOfSource(bwS, F).map((f) => f.id)).toEqual(['bitwarden-csv', 'bitwarden-json'])
  expect(formatsOfSource(prS, F).map((f) => f.id)).toEqual(['proton-csv'])
  expect(formatsOfSource(ffS, F)).toEqual([])
  const bw = formatsOfSource(bwS, F), op = formatsOfSource(opS, F)
  expect(chooseFormat(bw, 'export.csv', null)?.id).toBe('bitwarden-csv')
  expect(chooseFormat(bw, 'export.json', null)?.id).toBe('bitwarden-json')
  expect(chooseFormat(op, 'x.1pux', null)?.id).toBe('1pux')
  expect(chooseFormat(op, 'x.pdf', null)).toBeUndefined()
  // the title of the import page: a file brought over itself says so
  expect(sourceTitle(bwS)).toBe('Get your passwords out of Bitwarden')
  expect(sourceTitle(S('keepass', 'KeePass', ['kdbx', 'keepass-xml', 'keepass-csv']))).toBe('Bring over your KeePass file')
  expect(sourceTitle(S('beebeeb', 'Beebeeb Pass', ['beebeeb']))).toBe('Bring over your Beebeeb Pass file')
  // a file of another manager, when the guess knows it
  expect(foreignSource('proton-csv', bwS, [bwS, prS])?.id).toBe('proton-pass')
  expect(foreignSource('bitwarden-csv', bwS, [bwS, prS])).toBeUndefined()
  expect(foreignSource('proton-csv', undefined, [bwS, prS])).toBeUndefined()
})

test('the summary lists the counts and folds the rest into Other items', () => {
  const rows = summaryRows({ total: 1126, counts: { login: 1071, note: 46, identity: 2, passkey: 8, wifi: 3 }, skipped: [] })
  expect(rows).toEqual([['Logins', 1071], ['Notes', 46], ['Cards', 0], ['Identities', 2], ['Passkeys', 8], ['Other items', 3]])
})

test('AutoFill switches keep save and update together and the summary says what is on', () => {
  expect(ROWS.map((r) => r[0])).toEqual(['enabled', 'offerSave', 'suggestOtp'])
  const off = withSwitch(AUTOFILL_DEFAULT, 'offerSave', false)
  expect(off.offerSave).toBe(false); expect(off.offerUpdate).toBe(false); expect(off.enabled).toBe(true)
  expect(summaryLine({ ...off, never: ['a.nl', 'b.nl'] })).toBe('On: suggestions, two-factor codes, 2 sites skipped')
  expect(summaryLine({ ...AUTOFILL_DEFAULT, enabled: false, offerSave: false, suggestOtp: false })).toBe('All off')
})

test('an import counts what came in, what stayed out and what came in without a part', () => {
  const skipped = [{ label: 'Empty', reason: 'empty entry' }, { label: 'Bank', reason: 'attachment "a.pdf" not imported', kept: true },
    { label: 'Bank', reason: 'attachment "b.pdf" not imported', kept: true }]
  const d = importTally(13, skipped, [{ label: 'Long', reason: 'limit exceeded: item is 9 bytes sealed, max 8' }, { label: 'Beebeeb Pass', reason: 'not imported: http 409' }])
  expect(importTitle(d)).toBe('Imported with some items left out')
  expect(importSentences(d)).toEqual(['Imported 13 items.', '3 items were not imported.', '1 item came in without a part of it, such as a file. The list shows which.'])
  expect(d.out.map((r) => r.reason)).toEqual(['empty entry', 'This item is too big to save. A long note is often the reason.', 'not imported: http 409'])
  const parts = importTally(1, skipped.slice(1), [])
  expect(importTitle(parts)).toBe('Import finished')
  expect(importSentences(parts)[0]).toBe('Imported 1 item.')
  expect(importSentences(importTally(2, [], []))).toEqual(['Imported 2 items.'])
})

test('an import waits when the server asks for it, and goes on or is stopped', async () => {
  const done = { imported: 2, failed: [], preview: { total: 2, counts: {}, skipped: [] } }
  const asks = { ...done, imported: 1, wait: 1, job: 'j' }
  const calls: string[] = []
  const pass = { state: async () => 'unlocked', importContinue: async (j: string) => { calls.push('continue ' + j); return done },
    importCancel: async (j: string) => { calls.push('cancel ' + j); return done } } as unknown as Parameters<typeof importWaiting>[0]
  const heard: number[] = []
  expect(await importWaiting(pass, async () => asks, (n) => heard.push(n), new AbortController().signal)).toEqual(done)
  expect(heard).toEqual([1, 0])
  const stop = new AbortController()
  await importWaiting(pass, async () => asks, () => stop.abort(), stop.signal)
  expect(calls).toEqual(['continue j', 'cancel j'])
})

test('a lock ends a waiting import, and one that is not there any more says so', async () => {
  const asks = { imported: 1, failed: [], preview: { total: 2, counts: {}, skipped: [] }, wait: 1, job: 'j' }
  let now = 'locked', went = 0
  const pass = { state: async () => now, importContinue: async () => { went++; throw new Error('import_gone') } } as unknown as Parameters<typeof importWaiting>[0]
  const run = () => importWaiting(pass, async () => asks, () => {}, new AbortController().signal)
  await expect(run()).rejects.toThrow('locked')
  expect(went).toBe(0)
  now = 'unlocked'
  await expect(run()).rejects.toThrow(en['import.err.gone']!)
  expect(went).toBe(1)
})

test('an import that could not read another vault says so', async () => {
  const pass = { state: async () => 'unlocked' } as unknown as Parameters<typeof importWaiting>[0]
  let caught: any
  try { await importWaiting(pass, async () => { throw new Error('other_vault_unread') }, () => {}, new AbortController().signal) } catch (e) { caught = e }
  expect(caught?.message).toBe(en['import.err.otherVault'])
  expect(caught?.code).toBe('unreachable')
})

test('a second import says what was there', () => {
  expect(importSentences(importTally(0, [], [], { here: 16 }))).toEqual(['16 items were already in this vault.'])
  expect(importSentences(importTally(2, [], [], { here: 1, updated: 1 }))).toEqual(['Imported 2 items.', '1 item was already in this vault.',
    '1 item that was already here got what is new in the file.'])
})

test('every import format stands under a source, except Credential Exchange which is a file format only', async () => {
  const src = await Bun.file(new URL('../../crates/beebeeb-pass-import/src/lib.rs', import.meta.url)).text()
  const seg = src.slice(src.indexOf('pub fn id('), src.indexOf('pub fn label('))
  const ids = [...seg.matchAll(/Format::\w+ => "([^"]+)"/g)].map((m) => m[1]!)
  const pairs = new Map([...seg.matchAll(/Format::(\w+) => "([^"]+)"/g)].map((m) => [m[1]!, m[2]!]))
  const sources = await Bun.file(new URL('../../crates/beebeeb-pass-import/src/sources.rs', import.meta.url)).text()
  const covered = new Set<string>()
  for (const m of sources.matchAll(/formats: &\[([^\]]*)\]/g)) for (const f of m[1]!.matchAll(/Format::(\w+)/g)) covered.add(pairs.get(f[1]!)!)
  expect(ids).toContain('cxf')
  expect(ids.filter((id) => !covered.has(id))).toEqual(['cxf'])
  // The old per-format "how" lines are gone: the source list holds the steps now.
  expect(Object.keys(en).filter((k) => k.startsWith('import.how.'))).toEqual([])
})

// A tiny DOM for the wizard's import step (as in popup-xl.test.ts, plus querySelector on document).
class El {
  children: El[] = []
  listeners: Record<string, (ev?: any) => void> = {}
  attrs: Record<string, string> = {}
  className = ''
  text = ''
  value = ''
  disabled = false
  hidden = false
  style: Record<string, string> = {}
  files: any[] = []
  textContent = ''
  classList = { add() {}, remove() {} }
  constructor(public tag: string) {}
  append(...k: any[]) { for (const x of k) { if (typeof x === 'string') this.text += x; else this.children.push(x) } }
  replaceChildren(...k: any[]) { this.children = []; this.text = ''; this.append(...k) }
  addEventListener(n: string, f: (ev?: any) => void) { this.listeners[n] = f }
  setAttribute(k: string, v: string) { this.attrs[k] = v; if (k === 'value') this.value = v }
  removeAttribute(k: string) { delete this.attrs[k] }
  focus() {}
  querySelector(_sel: string): El | null { return null }
  remove() {}
  all(): El[] { return [this, ...this.children.flatMap((c) => c.all())] }
  get content(): string { return this.text + this.children.map((c) => c.content).join(' ') }
}
const tick = () => new Promise<void>((r) => setTimeout(r, 0))
const setupDom = () => {
  const g = globalThis as any
  g.document = {
    createElement: (t: string) => new El(t), createElementNS: (_n: string, t: string) => new El(t),
    querySelector: () => null, getElementById: () => new El('div'), body: new El('body'), addEventListener() {},
    createTextNode: (s: string) => s,
  }
}

test('a password-protected file asks for its password; a wrong one stays at the field, the right one imports', async () => {
  setupDom()
  const FORMAT = { id: 'kdbx', label: 'KeePass database (KDBX)', extensions: ['kdbx'], needsPassword: true }
  const preview = { total: 3, counts: { login: 3 }, skipped: [] }
  const previews: any[] = [], commits: any[] = []
  let nexts = 0
  const pass = {
    importFormats: async () => [FORMAT],
    importSources: async () => [],
    guessImportFormat: async () => 'kdbx',
    importPreview: async (...a: any[]) => { previews.push(a); if (a[2] !== 'right') throw new Error('wrong_password'); return preview },
    importCommit: async (...a: any[]) => { commits.push(a); return { imported: 3, updated: 0, here: 0, twice: 0, failed: [], preview } },
    vaults: async () => [{ id: 'v1', name: 'Personal', role: 'owner' }],
    state: async () => 'unlocked',
  }
  const w = { pass, next: () => { nexts++ }, back: () => {}, skip: () => {}, summary: {} } as unknown as Parameters<typeof step>[0]
  const main = step(w) as unknown as El
  await tick()
  const fileInput = main.all().find((e) => e.tag === 'input' && e.attrs.type === 'file')!
  const data = new Uint8Array([1, 2, 3, 4])
  fileInput.files = [{ name: 'export.kdbx', size: 4, arrayBuffer: async () => data.buffer.slice(0) }]
  fileInput.listeners.change!()
  await tick()
  const shown = main.content
  expect(shown).toContain(en['import.password.title']!)
  expect(shown).toContain(en['import.password.body']!)
  expect(shown).toContain(en['import.password.label']!)
  expect(shown).toContain(en['import.password.open']!)
  expect(previews.length).toBe(0)

  // Wrong password through Enter: the message is at the field and the field is emptied.
  let pw = main.all().find((e) => e.tag === 'input' && e.attrs.type === 'password')!
  pw.value = 'wrong'
  pw.listeners.keydown!({ key: 'Enter', preventDefault() {} })
  await tick()
  expect(previews.map((a) => a[2])).toEqual(['wrong'])
  const errEl = main.all().find((e) => e.className.split(' ').includes('error'))!
  expect(errEl.hidden).toBe(false)
  expect(errEl.textContent).toBe(en['import.password.wrong']!)
  pw = main.all().find((e) => e.tag === 'input' && e.attrs.type === 'password')!
  expect(pw.value).toBe('')

  // Right password through Open, then Import: it goes to importCommit as the last argument.
  const pw2 = main.all().find((e) => e.tag === 'input' && e.attrs.type === 'password')!
  pw2.value = 'right'
  const open = main.all().find((e) => e.tag === 'button' && e.text === en['import.password.open'])!
  open.listeners.click!()
  await tick()
  expect(previews.map((a) => a[2])).toEqual(['wrong', 'right'])
  const imp = main.all().find((e) => e.tag === 'button' && e.text === 'Import')!
  imp.listeners.click!()
  await tick()
  await tick()
  expect(commits.length).toBe(1)
  expect(commits[0]!.slice(0, 2)).toEqual(['v1', 'kdbx'])
  expect(commits[0]![3]).toBe('right')
  expect((commits[0]![2] as Uint8Array).length).toBe(4)
  expect(nexts).toBe(1)
  expect(w.summary.import).toBe(3)
})
