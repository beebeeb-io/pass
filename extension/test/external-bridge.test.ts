import { expect, test } from 'bun:test'
import { bridgeReply, PAGE_SRC, EXT_SRC } from '../src/external-bridge.ts'
import { HELLO } from '../src/external.ts'

const M = ['https://pass.beebeeb.io/*']
const msg = { source: PAGE_SRC, type: HELLO, id: 7 }

test('answers a hello from an allowed origin in the same window', () => {
  expect(bridgeReply(msg, 'https://pass.beebeeb.io', true, M, '1.2.3')).toEqual({ source: EXT_SRC, id: 7, installed: true, version: '1.2.3' })
})
test('no answer for other origins, frames, or shapes', () => {
  expect(bridgeReply(msg, 'https://evil.example', true, M, '1')).toBeUndefined()
  expect(bridgeReply(msg, 'https://pass.beebeeb.io.evil.example', true, M, '1')).toBeUndefined()
  expect(bridgeReply(msg, 'http://pass.beebeeb.io', true, M, '1')).toBeUndefined()
  expect(bridgeReply(msg, 'https://pass.beebeeb.io', false, M, '1')).toBeUndefined()
  expect(bridgeReply(msg, 'null', true, M, '1')).toBeUndefined()
  for (const m of [null, 'x', { type: HELLO }, { source: PAGE_SRC, type: 'other' }]) expect(bridgeReply(m, 'https://pass.beebeeb.io', true, M, '1')).toBeUndefined()
})
