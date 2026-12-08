import { expect, test } from 'bun:test'
import { PassCore } from '../../ui/src/pass/core.ts'

// Firefox: the server refuses a moz-extension origin that carries the bb_session cookie, so every API call
// (pre-auth ones included) must go with credentials 'omit', and with a Bearer header only once there is a token.
function recorder() {
  const calls: RequestInit[] = []
  const env = { local: {}, fetch: (async (_u: string, i: RequestInit) => { calls.push(i); return new Response('{}') }) as any,
    makeSession: async () => ({}), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {} } as any
  return { calls, pass: new PassCore(env) }
}

test('pre-auth call: credentials omit, no authorization header', async () => {
  const { calls, pass } = recorder()
  await pass.driver('POST', '/auth/opaque/login-start', '{}')
  expect(calls[0].credentials).toBe('omit')
  expect((calls[0].headers as Record<string, string>).authorization).toBeUndefined()
})

test('authed call: credentials omit and Bearer token', async () => {
  const { calls, pass } = recorder()
  await pass.driver('GET', '/pass/items', undefined, 'tok123')
  expect(calls[0].credentials).toBe('omit')
  expect((calls[0].headers as Record<string, string>).authorization).toBe('Bearer tok123')
})
