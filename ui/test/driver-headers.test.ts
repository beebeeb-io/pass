import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import type { Env } from '../src/pass.ts'

test('a driver call with an extra header reaches fetch', async () => {
  let seen: Record<string, string> = {}
  const env = { clientName: 'x', fetch: async (_u: string, init: RequestInit) => { seen = init.headers as Record<string, string>; return new Response('{}', { status: 200 }) } } as unknown as Env
  const core = new PassCore(env)
  const r = await core.driver('POST', '/p', '{}', 'tok', undefined, { 'X-Confirm-Token': 'c1' })
  expect(r.status).toBe(200)
  expect(seen['X-Confirm-Token']).toBe('c1')
  expect(seen.authorization).toBe('Bearer tok')
})
