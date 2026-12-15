import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { getSetting, setAutoLockMinutes, autoLockMinutes, setSetting } from '../src/pass/settings.ts'
import { AUTOLOCK_CHOICES, BROWSER_CLOSE_MIN, DEFAULT_AUTOLOCK_MIN, STAY_UNLOCKED_CHOICES, normAutoLock } from '../src/pass/types.ts'
import type { Env } from '../src/pass/types.ts'

function core() {
  const kv: Record<string, unknown> = {}
  const env = { local: { get: async (ks: string[]) => Object.fromEntries(ks.filter((k) => k in kv).map((k) => [k, kv[k]])),
    set: async (o: Record<string, unknown>) => { Object.assign(kv, o) }, remove: async () => {} }, scheduleLock() {}, cancelLock() {} } as unknown as Env
  return { c: new PassCore(env), kv }
}

test('new settings default: icons on, lock on sleep on, master key asked once', async () => {
  const { c } = core()
  expect(await getSetting(c, 'siteIcons')).toBe(true)
  expect(await getSetting(c, 'lockOnSleep')).toBe(true)
  expect(await getSetting(c, 'askMasterKey')).toBe('once')
})
test('new settings normalise junk and round-trip', async () => {
  const { c, kv } = core()
  kv.siteIcons = 'no'; kv.lockOnSleep = 0; kv.askMasterKey = 'sometimes'
  expect([await getSetting(c, 'siteIcons'), await getSetting(c, 'lockOnSleep'), await getSetting(c, 'askMasterKey')]).toEqual([true, true, 'once'])
  await setSetting(c, 'siteIcons', false); await setSetting(c, 'lockOnSleep', false); await setSetting(c, 'askMasterKey', 'always')
  expect([kv.siteIcons, kv.lockOnSleep, kv.askMasterKey]).toEqual([false, false, 'always'])
  expect([await getSetting(c, 'siteIcons'), await getSetting(c, 'lockOnSleep'), await getSetting(c, 'askMasterKey')]).toEqual([false, false, 'always'])
  await setSetting(c, 'askMasterKey', 'x' as never)
  expect(kv.askMasterKey).toBe('once')
})
test('Stay unlocked for: 15, 60, 240 and Browser closes are kept; older stored values stay valid', async () => {
  const { c } = core()
  expect([...STAY_UNLOCKED_CHOICES]).toEqual([15, 60, 240, BROWSER_CLOSE_MIN])
  for (const m of STAY_UNLOCKED_CHOICES) { expect(await setAutoLockMinutes(c, m)).toBe(m); expect(await autoLockMinutes(new PassCore(c.env))).toBe(m) }
  for (const m of [1, 5, 30, 1440, 10080, 43200]) expect(normAutoLock(m)).toBe(m)
  expect(AUTOLOCK_CHOICES).toContain(BROWSER_CLOSE_MIN)
  expect(normAutoLock(0)).toBe(DEFAULT_AUTOLOCK_MIN) // the old "Never"
  expect(normAutoLock('junk')).toBe(DEFAULT_AUTOLOCK_MIN)
})
