import { expect, test } from 'bun:test'

// pass-ext-feel 23: the popup asks the paired desktop for Touch ID / Hello by itself, once per open; a cancel leaves the plain screen.
const g = globalThis as any
g.document ??= { createElement: () => ({}), createElementNS: () => ({}), body: {}, addEventListener() {} }
g.chrome ??= { runtime: { id: 'me', sendMessage: async () => undefined, onMessage: { addListener() {} } }, storage: { local: {}, session: {} }, tabs: {} }
const { wantsAutoAsk, desktopFail, usable } = await import('../src/popup/lock.ts')
const { stayWords } = await import('../src/popup/auth.ts')

const paired = { host: true, paired: true, app: 'open' as const }
const live = { sessionEnded: false }

test('asks by itself when paired and the app answers, once per open', () => {
  expect(wantsAutoAsk(paired, live, false)).toBe(true)
  expect(wantsAutoAsk({ ...paired, app: 'locked' }, live, false)).toBe(true)
  expect(wantsAutoAsk(paired, live, true)).toBe(false) // already asked (or cancelled) in this open: only a click asks again
})

test('never asks unpaired, with the app closed, with no native host or after the session ended', () => {
  expect(wantsAutoAsk({ ...paired, paired: false }, live, false)).toBe(false)
  expect(wantsAutoAsk({ ...paired, app: 'closed' }, live, false)).toBe(false)
  expect(wantsAutoAsk({ ...paired, app: 'signed_out' }, live, false)).toBe(false)
  expect(wantsAutoAsk({ ...paired, host: false }, live, false)).toBe(false)
  expect(wantsAutoAsk(undefined, live, false)).toBe(false)
  expect(wantsAutoAsk(paired, { sessionEnded: true }, false)).toBe(false)
  expect(usable(undefined)).toBe(false)
})

test('a refusal is the person\'s choice; other failures are told', () => {
  expect(desktopFail(new Error('user cancelled'))).toBe('cancelled')
  expect(desktopFail(new Error('refused'))).toBe('cancelled')
  expect(desktopFail(new Error('app_closed'))).toBe('app_closed')
  expect(desktopFail(new Error('own_session_unopened'))).toBe('own_session_unopened')
  expect(desktopFail(new Error('timeout'))).toBe('failed')
})

test('in_window is not asked by itself', () => {
  expect(wantsAutoAsk({ ...paired, inWindow: true }, live, false)).toBe(false)
  expect(desktopFail(new Error('in_window'))).toBe('in_window')
})

test('the stay-unlocked line speaks the setting', () => {
  expect([stayWords(1), stayWords(15), stayWords(60), stayWords(120), stayWords(1440), stayWords(43200)]).toEqual(['1 minute', '15 minutes', '1 hour', '2 hours', '1 day', '30 days'])
})
