import { expect, test } from 'bun:test'
import { anchorState } from '../src/card-anchor.ts'

const box = { left: 100, top: 100, right: 300, bottom: 130 }
test('card stays while its field is on screen', () => {
  expect(anchorState(true, true, box, 1280, 800)).toBe('ok')
  expect(anchorState(true, true, { ...box, top: -10, bottom: 20 }, 1280, 800)).toBe('ok') // partly visible
})
test('card closes when the field is removed or hidden', () => {
  expect(anchorState(false, true, box, 1280, 800)).toBe('gone')
  expect(anchorState(true, false, box, 1280, 800)).toBe('gone')
})
test('card closes when the field is scrolled fully out of view', () => {
  expect(anchorState(true, true, { ...box, top: -50, bottom: 0 }, 1280, 800)).toBe('gone')
  expect(anchorState(true, true, { ...box, top: 800, bottom: 830 }, 1280, 800)).toBe('gone')
  expect(anchorState(true, true, { ...box, left: -300, right: 0 }, 1280, 800)).toBe('gone')
  expect(anchorState(true, true, { ...box, left: 1280, right: 1480 }, 1280, 800)).toBe('gone')
})

test('the card is an iframe of the extension and content.ts opens it with the gesture and the autoUnlock flag', async () => {
  const src = await Bun.file(new URL('../src/content.ts', import.meta.url)).text()
  expect(src).toContain("document.createElement('iframe')")
  expect(src).toContain("openFrame('suggest', gesture, role, t, e.timeStamp)")
  expect(src).toContain('autoUnlockFor(gesture, role, unlockSpent)')
  expect(src).toContain("case 'unlockTried': unlockSpent = true")
  // a scripted focus() opens nothing: only pointerdown / keyup that are trusted
  expect(src).toContain('!opensMenu(e.type, e.isTrusted)')
  expect(src).toContain("host.dataset[attr]") // data-shown-ms (speed measurement) stays
})
