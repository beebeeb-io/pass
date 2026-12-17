import { expect, test } from 'bun:test'
import { guardUnlocked } from '../src/pass/snapshot.ts'
import type { SessionLike } from '../src/pass/types.ts'

const clash = () => { throw new Error('recursive use of an object detected which would lead to unsafe aliasing in rust') }

test('isUnlocked answers with the last state while an async call holds the wasm borrow', () => {
  let busy = false, up = true
  const s = { isUnlocked: () => { if (busy) clash(); return up } } as unknown as SessionLike
  guardUnlocked(s)
  expect(s.isUnlocked()).toBe(true)
  busy = true
  expect(s.isUnlocked()).toBe(true)
  busy = false; up = false
  expect(s.isUnlocked()).toBe(false)
  busy = true
  expect(s.isUnlocked()).toBe(false) // a locked session stays locked
})

test('other errors still throw', () => {
  const s = { isUnlocked: () => { throw new Error('boom') } } as unknown as SessionLike
  guardUnlocked(s)
  expect(() => s.isUnlocked()).toThrow('boom')
})

test('a clash before any answered call stays locked', () => {
  const s = { isUnlocked: clash } as unknown as SessionLike
  guardUnlocked(s)
  expect(s.isUnlocked()).toBe(false)
})

test('isSignedIn answers with the last state while an async call holds the wasm borrow (the popup state() read)', () => {
  let busy = false, signed = true
  const s = { isUnlocked: () => true, isSignedIn: () => { if (busy) clash(); return signed } } as unknown as SessionLike
  guardUnlocked(s)
  expect(s.isSignedIn()).toBe(true)
  busy = true
  expect(s.isSignedIn()).toBe(true)
  busy = false; signed = false
  expect(s.isSignedIn()).toBe(false)
  busy = true
  expect(s.isSignedIn()).toBe(false)
})
