import { expect, test } from 'bun:test'
import { TILES, chooseFormat, summaryRows, tileFormats } from '../src/wizard/import.ts'
import { ROWS, summaryLine, withSwitch } from '../src/wizard/autofill.ts'
import { importSentences, importTally, importTitle } from '../../ui/src/app/import.ts'
import { en } from '../../ui/src/i18n/import.ts'
import { AUTOFILL_DEFAULT } from '../../ui/src/pass/settings.ts'

const F = [
  { id: 'bitwarden-csv', label: 'Bitwarden (CSV)', extensions: ['csv'] }, { id: 'bitwarden-json', label: 'Bitwarden (JSON)', extensions: ['json'] },
  { id: '1pux', label: '1Password (1pux)', extensions: ['1pux'] }, { id: '1password-csv', label: '1Password (CSV)', extensions: ['csv'] },
  { id: 'proton-csv', label: 'Proton Pass (CSV)', extensions: ['csv'] },
]

test('a tile finds its manager formats; the file extension picks the variant', () => {
  expect(TILES.length).toBe(9)
  expect(tileFormats(F, 'bitwarden').map((f) => f.id)).toEqual(['bitwarden-csv', 'bitwarden-json'])
  expect(tileFormats(F, 'proton').map((f) => f.id)).toEqual(['proton-csv'])
  expect(tileFormats(F, 'firefox')).toEqual([])
  const bw = tileFormats(F, 'bitwarden'), op = tileFormats(F, '1password')
  expect(chooseFormat(bw, 'export.csv', null)?.id).toBe('bitwarden-csv')
  expect(chooseFormat(bw, 'export.json', null)?.id).toBe('bitwarden-json')
  expect(chooseFormat(op, 'x.1pux', null)?.id).toBe('1pux')
  expect(chooseFormat(op, 'x.pdf', null)).toBeUndefined()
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

test('every import format has a text that says where its file comes from', async () => {
  const src = await Bun.file(new URL('../../crates/beebeeb-pass-import/src/lib.rs', import.meta.url)).text()
  const ids = [...src.slice(src.indexOf('pub fn id(')).split('\n    }\n')[0]!.matchAll(/Format::\w+ => "([^"]+)"/g)].map((m) => m[1]!)
  expect(ids).toContain('cxf')
  expect(ids.filter((id) => !en[`import.how.${id}`])).toEqual([])
})
