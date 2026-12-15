import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import * as settings from '../src/pass/settings.ts'
import type { Env } from '../src/pass/types.ts'

function core() {
  const kv: Record<string, unknown> = {}
  const env = { local: { get: async (ks: string[]) => Object.fromEntries(ks.filter((k) => k in kv).map((k) => [k, kv[k]])),
    set: async (o: Record<string, unknown>) => { Object.assign(kv, o) }, remove: async (ks: string[]) => { for (const k of ks) delete kv[k] } },
  scheduleLock() {}, cancelLock() {} } as unknown as Env
  return { c: new PassCore(env), kv }
}

test('auto-lock defaults to 30 days, "never" (0) reads as 30 days; junk falls back to 30 days', async () => {
  const { c, kv } = core()
  expect(await settings.getSetting(c, 'autoLockMin')).toBe(43200)
  await settings.setSetting(c, 'autoLockMin', 1440)
  expect(kv.autoLockMin).toBe(1440)
  const again = new PassCore(c.env)
  expect(await settings.getSetting(again, 'autoLockMin')).toBe(1440)
  await settings.setSetting(c, 'autoLockMin', 0)
  expect(kv.autoLockMin).toBe(43200)
  await settings.setSetting(c, 'autoLockMin', 7)
  expect(await settings.getSetting(c, 'autoLockMin')).toBe(43200)
})

test('theme, clip, askReveal round-trip and default', async () => {
  const { c } = core()
  expect(await settings.getSetting(c, 'theme')).toBe('system')
  expect(await settings.getSetting(c, 'clipSecs')).toBe(30)
  expect(await settings.getSetting(c, 'askReveal')).toBe(false)
  await settings.setSetting(c, 'theme', 'dark'); await settings.setSetting(c, 'clipSecs', 0); await settings.setSetting(c, 'askReveal', true)
  expect(await settings.getSetting(c, 'theme')).toBe('dark')
  expect(await settings.getSetting(c, 'clipSecs')).toBe(0)
  expect(await settings.getSetting(c, 'askReveal')).toBe(true)
})
