import { expect, test } from 'bun:test'

// content.ts runs on import (listeners, a pending-offer ask), so the globals it touches are stubbed first.
const g = globalThis as any
const saved = { chrome: g.chrome, document: g.document, window: g.window }
const noop = () => undefined
g.chrome = { runtime: { id: 'x', sendMessage: (_m: unknown, cb: (r: unknown) => void) => cb(undefined), onMessage: { addListener: noop }, connect: () => ({ onMessage: { addListener: noop }, onDisconnect: { addListener: noop }, postMessage: noop }), getURL: (s: string) => s, lastError: undefined } }
g.document = { addEventListener: noop, createElementNS: undefined, getElementById: () => null }
g.window = { addEventListener: noop, setTimeout: g.setTimeout }
const { anchorState } = await import('../src/content.ts')
for (const [k, v] of Object.entries(saved)) { if (v === undefined) delete g[k]; else g[k] = v } // other test files share this process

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
