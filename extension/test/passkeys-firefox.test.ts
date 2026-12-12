import { expect, test } from 'bun:test'
import { passkeysOff } from '../src/passkeys-page.ts'
import { listenPasskeys } from '../src/passkeys-bg.ts'

test('passkeys are off on Firefox only', () => {
  expect(passkeysOff('Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:128.0) Gecko/20100101 Firefox/128.0')).toBe(true)
  expect(passkeysOff('Mozilla/5.0 (Macintosh) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36')).toBe(false)
})
test('listenPasskeys does nothing when off (no chrome.* touched)', () => {
  expect(() => listenPasskeys({} as never, true)).not.toThrow()
})
