import { expect, test } from 'bun:test'
import { BROWSER_CLOSE_MIN } from '../../ui/src/pass/types.ts'
import { bioName } from '../src/platform.ts'
import { pinShape, recommended, stayLabel, unlockSummary } from '../src/wizard/unlock.ts'
import { onToolbar } from '../src/wizard/toolbar.ts'
import { RELOAD_LINE, doneLines } from '../src/wizard/done.ts'

test('Touch ID is recommended only with the desktop paired; Windows says Hello', () => {
  expect(recommended(true)).toBe('bio'); expect(recommended(false)).toBe('pin')
  expect(bioName(false)).toBe('Touch ID'); expect(bioName(true)).toBe('Windows Hello')
  expect(stayLabel(60)).toBe('1 hour'); expect(stayLabel(BROWSER_CLOSE_MIN)).toBe('Browser closes')
  expect(unlockSummary('pin', 240, false)).toBe('PIN on, stays unlocked for 4 hours')
  expect(unlockSummary('bio', BROWSER_CLOSE_MIN, false)).toBe('Touch ID on, stays unlocked until the browser closes')
  expect(unlockSummary('password', 60, false)).toBe('Password, stays unlocked for 1 hour')
})

test('the last line of the last page is always there and says a reload is needed', () => {
  expect(RELOAD_LINE).toBe('Pages that were already open need a reload once. After that Pass works there too.')
})

test('a PIN is six digits', () => { expect(pinShape('123456')).toBe(true); expect(pinShape('12345')).toBe(false); expect(pinShape('12345a')).toBe(false) })

test('the toolbar step ticks from isOnToolbar, and stays quiet without the call', async () => {
  expect(await onToolbar({ getUserSettings: async () => ({ isOnToolbar: true }) })).toBe(true)
  expect(await onToolbar({ getUserSettings: async () => ({ isOnToolbar: false }) })).toBe(false)
  expect(await onToolbar({})).toBe(false); expect(await onToolbar(undefined)).toBe(false)
  expect(await onToolbar({ getUserSettings: async () => { throw new Error('x') } })).toBe(false)
})

test('the done summary matches what was set and what was skipped', () => {
  const l = doneLines({ account: 'a@beebeeb.io', unlock: 'PIN on, stays unlocked for 1 hour', toolbar: 'pinned', desktop: 'skipped', import: 12 })
  expect(l.map((x) => x.on)).toEqual([true, true, true, false, false, true])
  expect(l[0]!.text).toBe('Signed in as a@beebeeb.io'); expect(l[4]!.note).toBe('Pair later in Settings'); expect(l[5]!.text).toBe('12 items imported')
  expect(doneLines({ toolbar: 'skipped', import: 'skipped' }).filter((x) => x.on)).toEqual([])
  expect(doneLines({ import: 'here' }).filter((x) => x.on).map((x) => x.text)).toEqual(['The items in your file were already here'])
})
