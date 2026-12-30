import { expect, test } from 'bun:test'
import { CHECK_MS, nextCheck, shouldOffer, startOtp } from '../src/inpage/otp.ts'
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
test('nextCheck: first check now, then once per half second', () => {
  expect(nextCheck(1000, 0)).toBe(0)
  expect(nextCheck(1200, 1000)).toBe(CHECK_MS - 200)
  expect(nextCheck(1500, 1000)).toBe(0)
  expect(nextCheck(2500, 1000)).toBe(0)
})
test('a page without an input is not looked at', async () => {
  const g = globalThis as any
  const saved = { document: g.document, window: g.window, MutationObserver: g.MutationObserver }
  let finds = 0
  const intervals: Array<() => void> = []
  g.document = { hidden: false, addEventListener: () => {}, removeEventListener: () => {} }
  g.window = {
    setInterval: (f: () => void) => { intervals.push(f); return 1 },
    clearInterval: () => {},
    setTimeout: (f: () => void) => { f(); return 1 },
    clearTimeout: () => {},
  }
  g.MutationObserver = class { observe() {} disconnect() {} }
  try {
    const stop = startOtp({
      any: () => false,
      find: () => { finds++; return undefined },
      shown: () => false,
      open: () => { finds++ },
      close: () => {},
    })
    await new Promise((r) => setTimeout(r, 0))
    for (const f of intervals) f()
    expect(finds).toBe(0)
    stop()
  } finally {
    g.document = saved.document
    g.window = saved.window
    g.MutationObserver = saved.MutationObserver
  }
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
