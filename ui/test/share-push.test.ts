import { expect, test } from 'bun:test'
import { pushItemShares } from '../src/pass/share.ts'
import type { PassCore } from '../src/pass/core.ts'

const core = (push: () => Promise<number>) => ({ s: () => ({ pushItemShares: push }) }) as unknown as PassCore

test('a failed share push does not throw: the save stays a success and a warning comes back', async () => {
  const warn = await pushItemShares(core(async () => { throw new Error('network down') }), 'v', 'i')
  expect(warn).toContain('Saved, but the shared copies were not updated')
  expect(warn).toContain('network down')
})

test('a push that works returns no warning', async () => {
  expect(await pushItemShares(core(async () => 2), 'v', 'i')).toBeUndefined()
})
