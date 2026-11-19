import { afterEach, expect, test } from 'bun:test'
import { isPasskeyCancel, isPasskeyNoPrf, offerView } from '../src/app/lockscreen.ts'
import { PASSKEY_SIGNIN } from '../src/app/auth.ts'
import { en } from '../src/i18n/lockscreen.ts'

const g = globalThis as any
afterEach(() => { delete g.PublicKeyCredential })

test('offer shows the passkey copy and button when available, and not otherwise', () => {
  g.PublicKeyCredential = class {}
  const on = offerView(true, false)
  expect(on.passkey).toBe(true)
  expect(en[on.bodyKey]).toBe('Use a passkey saved on this device or a security key instead of typing your password. Your vault password still works.')
  expect(offerView(false, false).passkey).toBe(false) // wasm cannot
  delete g.PublicKeyCredential
  expect(offerView(true, false).passkey).toBe(false) // no PublicKeyCredential in the page
})

test('no_prf / NotSupported replaces the offer with the PIN suggestion', () => {
  g.PublicKeyCredential = class {}
  expect(isPasskeyNoPrf(new Error('passkey_no_prf'))).toBe(true)
  const nse = new Error('x'); nse.name = 'NotSupportedError'
  expect(isPasskeyNoPrf(nse)).toBe(true)
  expect(isPasskeyNoPrf(new Error('boom'))).toBe(false)
  const v = offerView(true, true)
  expect(v.passkey).toBe(false)
  expect(en[v.bodyKey]).toContain('Set a PIN')
})

test('cancelling the system prompt is not an error', () => {
  const c = new Error('x'); c.name = 'NotAllowedError'
  expect(isPasskeyCancel(c)).toBe(true)
  expect(isPasskeyCancel(new Error('passkey_no_prf'))).toBe(false)
})

test('sign-in screen has no passkey button', () => { expect(PASSKEY_SIGNIN).toBe(false) })
