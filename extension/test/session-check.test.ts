import { expect, test } from 'bun:test'
import { PassCore } from '../../ui/src/pass/core.ts'
import { checkSession, createSessionCheck } from '../src/session-check.ts'

function coreWith(listVaults: () => Promise<unknown>, unlocked = true) {
  const kv: Record<string, unknown> = { session: 'x' }
  const env = { local: {
    get: async (k: string[]) => Object.fromEntries(k.filter((n) => n in kv).map((n) => [n, kv[n]])),
    set: async (i: Record<string, unknown>) => void Object.assign(kv, i),
    remove: async (k: string[]) => void k.forEach((n) => delete kv[n]),
  } } as any
  const core = new PassCore(env)
  core.session = { isUnlocked: () => unlocked, listVaults, free: () => undefined, lock: () => undefined, signOut: () => undefined } as any
  return { core, kv }
}

test('a 401 on the check ends the session: dropped, marked ended, no resume session', async () => {
  const { core, kv } = coreWith(async () => { throw new Error('http 401 unauthorized') })
  expect(await checkSession(core)).toBe(true)
  expect(core.session).toBeUndefined()
  expect((kv.ended as { reason: string }).reason).toBe('revoked')
  expect(kv.session).toBeUndefined()
})

test('a good answer, an offline error or a locked session change nothing', async () => {
  const ok = coreWith(async () => [])
  expect(await checkSession(ok.core)).toBe(false)
  expect(ok.core.session).toBeDefined()
  const off = coreWith(async () => { throw new Error('network down') })
  expect(await checkSession(off.core)).toBe(false)
  expect(off.core.session).toBeDefined()
  expect(off.kv.ended).toBeUndefined()
  let asked = 0
  const locked = coreWith(async () => { asked++; return [] }, false)
  expect(await checkSession(locked.core)).toBe(false)
  expect(asked).toBe(0)
})

test('the timer checks on its period, once, and stops', async () => {
  let n = 0
  const { core } = coreWith(async () => { n++; return [] })
  const c = createSessionCheck({ core: () => core, everyMs: 10 })
  c.start(); c.start()
  await new Promise((r) => setTimeout(r, 75))
  c.stop()
  const seen = n
  expect(seen).toBeGreaterThanOrEqual(2)
  await new Promise((r) => setTimeout(r, 40))
  expect(n).toBe(seen)
})
