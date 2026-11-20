import { expect, test } from 'bun:test'
import { FOCUSABLE, avatarHue, avatarInitial, placeMenu } from '../src/app/ui.ts'

const vp = { w: 1000, h: 800 }
test('placeMenu opens below the anchor', () => {
  expect(placeMenu({ left: 100, top: 100, bottom: 130 }, { w: 200, h: 150 }, vp)).toEqual({ left: 100, top: 134 })
})
test('placeMenu flips up near the bottom', () => {
  expect(placeMenu({ left: 100, top: 700, bottom: 730 }, { w: 200, h: 150 }, vp)).toEqual({ left: 100, top: 546 })
})
test('placeMenu clamps right edge and tall menus', () => {
  expect(placeMenu({ left: 950, top: 100, bottom: 130 }, { w: 200, h: 150 }, vp).left).toBe(796)
  expect(placeMenu({ left: 0, top: 10, bottom: 40 }, { w: 100, h: 900 }, vp).top).toBe(4)
})
test('focusable selector covers controls, not disabled or tabindex -1', () => {
  for (const s of ['button:not([disabled])', 'input:not([disabled])', 'select:not([disabled])', 'textarea:not([disabled])', 'a[href]']) expect(FOCUSABLE).toContain(s)
  expect(FOCUSABLE).toContain('[tabindex]:not([tabindex="-1"])')
})
test('avatar helpers are stable', () => {
  expect(avatarHue('a@b.nl')).toBe(avatarHue('A@B.nl'))
  expect(avatarHue('x')).toMatch(/^[a-e]$/)
  expect(avatarInitial(' guus')).toBe('G')
  expect(avatarInitial('')).toBe('?')
})
