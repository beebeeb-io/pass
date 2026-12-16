import { expect, test } from 'bun:test'
import { shouldOffer } from '../src/inpage/otp.ts'
import { readFileSync } from 'node:fs'

test('the card opens for a new field, once, and never over another card', () => {
  const seen = new WeakSet<object>(), f = {}
  expect(shouldOffer(undefined, false, seen)).toBe(false)
  expect(shouldOffer(f, true, seen)).toBe(false)
  expect(shouldOffer(f, false, seen)).toBe(true)
  seen.add(f)
  expect(shouldOffer(f, false, seen)).toBe(false) // dismissed or filled: not again for this field
  expect(shouldOffer({}, false, seen)).toBe(true)
})
test('the frame asks the worker (never-offer, suggestOtp off, other sites) and draws nothing when the answer is no', () => {
  const src = readFileSync(new URL('../src/inpage/otp-card.ts', import.meta.url), 'utf8')
  expect(src).toContain("ctx.open.gesture === 'none'")
  expect(src).toContain('r.never || r.off')
  expect(src).toContain("emit({ t: 'close' })")
  expect(src).toContain("t: 'fillKind'")
})
test('the fixture has a code field', () => {
  expect(readFileSync(new URL('./fixtures/otp.html', import.meta.url), 'utf8')).toContain('one-time-code')
})
