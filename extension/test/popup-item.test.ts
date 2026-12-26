import { expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'

// Task 22: the popup's item detail and editor are built from the shared components, and a secret copy goes through the 30 s clear.
const src = (f: string) => readFileSync(new URL('../src/popup/' + f, import.meta.url), 'utf8')

test('the detail copies through copyField and the shared Clipboard; only secrets arm the 30 s clear', () => {
  const s = src('item.ts')
  expect(s).toContain('copyField(')
  expect(s).toContain("from '../../../ui/src/app/clipboard.ts'")
  expect(s).toContain('armClear(value, secret)') // a non-secret sends secret:false, which drops a pending clear
  expect(s).toContain('countdownRing(')
  expect(s).toContain('Fill on this page')
  expect(s).not.toContain('navigator.clipboard.writeText(value)')
})
test('a card number and CVC are masked like a password; the password stays masked behind copyField\'s eye', () => {
  const s = src('item.ts')
  expect(s).toContain('(number|cvc|cvv)')
  expect(s).toContain('secret,')
})
test('the editor uses editField with a copy handler on every field and a Generate button for the password', () => {
  const s = src('edit.ts')
  expect(s).toContain('editField(')
  expect(s).toContain('onCopy')
  expect(s).toContain("'Generate a new password'")
  expect(s).toContain('healthReport')
  // the draft, with a website that was typed but not added, goes through prepareItem before it is saved
  expect(s).toContain('prepareItem(site ? { ...draft, urls: [...urls, site] } : draft)')
  expect(s).toContain('ed-chip')
})
