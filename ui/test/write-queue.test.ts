import { expect, test } from 'bun:test'
import { createQueue } from '../src/pass/items.ts'

test('runs in order, one in flight', async () => {
  const q = createQueue()
  let live = 0, max = 0
  const log: number[] = []
  const job = (n: number, ms: number) => q(async () => { live++; max = Math.max(max, live); await new Promise((r) => setTimeout(r, ms)); live--; log.push(n); return n })
  const r = await Promise.all([job(1, 15), job(2, 1), job(3, 5)])
  expect(r).toEqual([1, 2, 3]); expect(log).toEqual([1, 2, 3]); expect(max).toBe(1)
})
test('an error does not stall the queue', async () => {
  const q = createQueue()
  const a = q(async () => { throw new Error('x') })
  const b = q(async () => 'ok')
  await expect(a).rejects.toThrow('x')
  expect(await b).toBe('ok')
})
