import { expect, test } from 'bun:test'
import { attention, healthScore, issueCount } from '../src/app/health.ts'

test('healthScore counts only inspected items', () => {
  expect(healthScore(1, 1)).toBe(0) // 1 weak login + 3 cards
  expect(healthScore(4, 1)).toBe(75)
  expect(healthScore(0, 0)).toBe(100)
  expect(healthScore(2, 5)).toBe(0)
})

test('issueCount counts each item once', () => {
  const rep = { weak: ['a', 'b'], reused: [['b', 'c']], http: ['a'], missing2fa: [], old: ['d'], breached: [] } as any
  expect(issueCount(rep)).toBe(4)
})

test('one password needs attention, two need it', () => {
  expect(attention(1)).toBe('1 password needs attention.')
  expect(attention(2)).toBe('2 passwords need attention.')
})
