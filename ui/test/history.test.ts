import { expect, test } from 'bun:test'
import { normaliseRevisions } from '../src/pass/history.ts'

const item = { id: 'i' } as never
const MS = 1_700_000_000_000

test('snake and camel input both give createdAt in ms', () => {
  const out = normaliseRevisions([
    { revision: 2, created_at: MS / 1000, item },
    { revision: 1, createdAt: MS, item },
  ])
  expect(out.map(r => r.createdAt)).toEqual([MS, MS])
})

test('seconds, ms and ISO all convert', () => {
  const out = normaliseRevisions([
    { revision: 3, created_at: '2023-11-14T22:13:20.000Z', item },
    { revision: 2, created_at: MS, item },
    { revision: 1, created_at: MS / 1000, item },
  ])
  expect(out.map(r => r.createdAt)).toEqual([MS, MS, MS])
  expect(normaliseRevisions([{ revision: 1, item }])[0]!.createdAt).toBe(0)
})

test('seq is contiguous 1..n, newest first, revision kept', () => {
  const out = normaliseRevisions([
    { revision: 2, created_at: 1, item },
    { revision: 30, created_at: 3, item },
    { revision: 16, created_at: 2, item },
    { revision: 17, created_at: 2, item },
  ])
  expect(out.map(r => r.revision)).toEqual([30, 17, 16, 2])
  expect(out.map(r => r.seq)).toEqual([4, 3, 2, 1])
})
