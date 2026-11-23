import { expect, test } from 'bun:test'
import { fmtDate, fmtDay, plainError } from '../src/app/format.ts'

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
})

test('fmtDay date-only string is local, not UTC', () => {
  expect(fmtDay('1990-04-12')).toBe('12 Apr 1990')
  expect(fmtDay('2026-01-01')).toBe('1 Jan 2026')
})
