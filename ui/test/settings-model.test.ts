import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { getSetting, setAutoLockMinutes, autoLockMinutes, setSetting } from '../src/pass/settings.ts'
import { AUTOLOCK_CHOICES, BROWSER_CLOSE_MIN, DEFAULT_AUTOLOCK_MIN, STAY_UNLOCKED_CHOICES, normAutoLock } from '../src/pass/types.ts'
import { paneOf, railTabs } from '../src/app/settings.ts'
import type { Env } from '../src/pass/types.ts'

function core() {
  const kv: Record<string, unknown> = {}
  const env = { local: { get: async (ks: string[]) => Object.fromEntries(ks.filter((k) => k in kv).map((k) => [k, kv[k]])),
    set: async (o: Record<string, unknown>) => { Object.assign(kv, o) }, remove: async () => {} }, scheduleLock() {}, cancelLock() {} } as unknown as Env
  return { c: new PassCore(env), kv }
}

test('new settings default: icons on, lock on sleep on', async () => {
  const { c } = core()
  expect(await getSetting(c, 'siteIcons')).toBe(true)
  expect(await getSetting(c, 'lockOnSleep')).toBe(true)
})
test('new settings normalise junk and round-trip', async () => {
  const { c, kv } = core()
  kv.siteIcons = 'no'; kv.lockOnSleep = 0
  expect([await getSetting(c, 'siteIcons'), await getSetting(c, 'lockOnSleep')]).toEqual([true, true])
  await setSetting(c, 'siteIcons', false); await setSetting(c, 'lockOnSleep', false)
  expect([kv.siteIcons, kv.lockOnSleep]).toEqual([false, false])
  expect([await getSetting(c, 'siteIcons'), await getSetting(c, 'lockOnSleep')]).toEqual([false, false])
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
test('the web vault has no Desktop app and no AutoFill; a link to them opens Auto-lock', () => {
  const names = (ext: boolean) => railTabs(ext).map(([k]) => k)
  expect(names(true)).toEqual(['account', 'autolock', 'autofill', 'appearance', 'desktop', 'data', 'about'])
  expect(names(false)).toEqual(['account', 'autolock', 'appearance', 'data', 'about'])
  for (const k of ['desktop', 'autofill']) { expect(paneOf(k, false)).toBe('autolock'); expect(paneOf(k, true)).toBe(k as any) }
  for (const k of [undefined, 'general']) expect(paneOf(k, true)).toBe('autolock')
  expect(paneOf('data', false)).toBe('data')
})
