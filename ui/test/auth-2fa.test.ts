import { expect, test } from 'bun:test'
import { keepsPendingPassword } from '../src/pass/auth.ts'

test('keepsPendingPassword: kept for retryable failures', () => {
  for (const m of ['invalid code', 'wrong code', '429 Too Many Requests', 'Failed to fetch', '503 Service Unavailable', 'request timed out', 'network error'])
    expect(keepsPendingPassword(new Error(m))).toBe(true)
})
test('keepsPendingPassword: dropped when the partial session is gone', () => {
  for (const m of ['401 partial session expired', 'unauthorized', 'not signed in'])
    expect(keepsPendingPassword(new Error(m))).toBe(false)
})
