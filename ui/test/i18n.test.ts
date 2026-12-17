import { expect, test } from 'bun:test'
import { addCatalog, locale, setLocale, t } from '../src/i18n.ts'
import { PANELS } from '../src/app/app.ts'

test('missing key returns the key', () => { expect(t('nope.key')).toBe('nope.key') })
test('vars and locale', () => {
  addCatalog('en', { 'x.hi': 'Hi {name}, {n}' })
  expect(t('x.hi', { name: 'A', n: 2 })).toBe('Hi A, 2')
  setLocale('zz'); expect(locale()).toBe('en')
})
test('every Panel kind routes to a module', () => {
  const kinds = ['item', 'edit', 'generator', 'import', 'settings', 'list', 'history', 'share', 'shared', 'send', 'emergency', 'travel', 'health', 'export', 'account', 'approve', 'password']
  for (const k of kinds) expect(typeof (PANELS as Record<string, unknown>)[k]).toBe('function')
  expect(Object.keys(PANELS).sort()).toEqual([...kinds].sort())
})
