import { expect, test } from 'bun:test'
import { groupCode, totpState } from '../src/totp.ts'

// RFC 6238 appendix B, SHA-1, secret "12345678901234567890" (base32 below), 8 digits.
const S = 'GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ'
test('RFC 6238 vectors', async () => {
  expect((await totpState(`otpauth://totp/x?secret=${S}&digits=8`, 59_000)).code).toBe('94287082')
  expect((await totpState(`otpauth://totp/x?secret=${S}&digits=8`, 1111111109_000)).code).toBe('07081804')
})
test('remaining counts down within the period', async () => {
  expect((await totpState(S, 59_000)).remaining).toBe(1)
  expect((await totpState(S, 60_000)).remaining).toBe(30)
})
test('group', () => { expect(groupCode('482913')).toBe('482 913') })
