import { expect, test } from 'bun:test'
import { stayChoices } from '../src/app/settings.ts'
import { BROWSER_CLOSE_MIN, DEFAULT_AUTOLOCK_MIN } from '../src/pass/types.ts'

test('Browser closes stores BROWSER_CLOSE_MIN, not the 30-day default', () => {
  const c = stayChoices(60)
  expect(c.find(([, l]) => l === 'Browser closes')?.[0]).toBe(BROWSER_CLOSE_MIN)
  expect(c.map(([m]) => m)).not.toContain(DEFAULT_AUTOLOCK_MIN)
})
test('current choice always shows: wizard Browser closes, and the 30-day default has its own label', () => {
  expect(stayChoices(BROWSER_CLOSE_MIN).some(([m, l]) => m === BROWSER_CLOSE_MIN && l === 'Browser closes')).toBe(true)
  const d = stayChoices(DEFAULT_AUTOLOCK_MIN)
  expect(d.find(([m]) => m === DEFAULT_AUTOLOCK_MIN)?.[1]).toBe('30 days')
  expect(d.find(([, l]) => l === 'Browser closes')?.[0]).toBe(BROWSER_CLOSE_MIN)
})
