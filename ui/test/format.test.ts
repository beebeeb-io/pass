import { expect, test } from 'bun:test'
import { fmtDate, fmtDay, parseDay, plainError } from '../src/app/format.ts'

test('fmtDate: ms, seconds, ISO, invalid (run with TZ=Europe/Amsterdam)', () => {
  const tz = Intl.DateTimeFormat().resolvedOptions().timeZone
  if (tz === 'Europe/Amsterdam') {
    expect(fmtDate(1795183980000)).toBe('20 Nov 2026, 15:13')
    expect(fmtDate(1795183980)).toBe('20 Nov 2026, 15:13')
    expect(fmtDate('2026-11-20T14:13:00Z')).toBe('20 Nov 2026, 15:13')
  }
  expect(fmtDate(1795183980)).toBe(fmtDate(1795183980000))
  expect(fmtDate(undefined)).toBe('')
  expect(fmtDate('abc')).toBe('')
  expect(fmtDate('')).toBe('')
  expect(fmtDate(NaN)).toBe('')
})
test('fmtDay', () => {
  expect(fmtDay('1990-04-12T12:00:00')).toBe('12 Apr 1990')
  expect(fmtDay('abc')).toBe('')
})
test('plainError', () => {
  const e = plainError('http 403: {"error":"forbidden"}')
  expect(e).not.toContain('{')
  expect(e).not.toContain('http')
  expect(e).toBe("You can't do that here.")
  expect(plainError(new Error('http 401: {}'))).toBe('You were signed out.')
  expect(plainError(new Error('http 409: x'))).toContain('Someone else')
  expect(plainError(new Error('http 503: {"e":1}'))).toContain("can't do that right now")
  expect(plainError(new TypeError('Failed to fetch'))).toContain('offline')
  expect(plainError(new Error('Wrong password'))).toBe('Wrong password')
  expect(plainError(new Error('recursive use of an object detected which would lead to unsafe aliasing in rust'))).toBe('Something went wrong. Try again.')
  expect(plainError(undefined)).toBe('Something went wrong. Try again.')
  expect(plainError(new Error('auth: key_entry_not_yours'))).toBe('Only the owner of this vault can change this entry.')
  expect(plainError(new Error('auth: key_entry_open'))).toContain('Check your connection')
  expect(plainError(new Error('auth: travel_mode'))).toContain('Travel mode is on')
  expect(plainError(new Error('encryption failed: key_entry_check'))).toBe('Something went wrong. Try again.')
})
test("plainError: the crate's own errors are a sentence", () => {
  const unfinished = "Pass couldn't finish this. Check your connection, then try again."
  expect(plainError(new Error('network: bad response: vaults'))).toBe(unfinished)
  expect(plainError(new Error('network: bad response: travel_mode'))).toBe(unfinished)
  expect(plainError(new Error('network: JsValue(TypeError: Failed to fetch)'))).toContain('offline')
  expect(plainError(new Error('conflict:7'))).toContain('Someone else')
  expect(plainError(new Error('limit exceeded: vault has 10000 items'))).toContain('vault is full')
  expect(plainError(new Error('limit exceeded: item is 9 bytes sealed, max 8'))).toBe('This item is too big to save. A long note is often the reason.')
  for (const m of ['bad format: not a confirmed contact', 'encryption failed: kdf', 'decryption failed', 'unknown vault 1', 'cache: gone'])
    expect(plainError(new Error(m))).toBe('Something went wrong. Try again.')
})

test('fmtDay date-only string is local, not UTC', () => {
  expect(fmtDay('1990-04-12')).toBe('12 Apr 1990')
  expect(fmtDay('2026-01-01')).toBe('1 Jan 2026')
})

test('parseDay reads what fmtDay writes, and refuses what is no day', () => {
  expect(parseDay('12 Apr 1990')).toBe('1990-04-12')
  expect(parseDay(' 1 january 2026 ')).toBe('2026-01-01')
  expect(parseDay('1990-04-12')).toBe('1990-04-12')
  expect(parseDay(fmtDay('2026-12-24'))).toBe('2026-12-24')
  for (const v of ['', '31 Feb 2026', '12/24/2026', '1990', '3 Foo 2026']) expect(parseDay(v)).toBeUndefined()
})
