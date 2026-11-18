import { expect, test } from 'bun:test'
import { AUTOFILL_DEFAULT, normAutofill } from '../src/app/settings.ts'
import { en } from '../src/i18n/settings.ts'

test('normAutofill: missing or junk is everything on; booleans are kept', () => {
  expect(normAutofill(undefined)).toEqual(AUTOFILL_DEFAULT)
  expect(normAutofill('x')).toEqual(AUTOFILL_DEFAULT)
  expect(normAutofill({ cards: false, totp: 'no' })).toEqual({ ...AUTOFILL_DEFAULT, cards: false })
})
test('every autofill switch has a label and a sub in en', () => {
  for (const k of Object.keys(AUTOFILL_DEFAULT)) { expect(en[`settings.autofill.${k}`]).toBeTruthy(); expect(en[`settings.autofill.${k}.sub`]).toBeTruthy() }
})
