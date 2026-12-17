import { expect, test } from 'bun:test'
import { createIdleLock } from '../src/idle-lock.ts'

function rig(settings: Record<string, unknown>, state = 'unlocked') {
  let cb: (s: string) => void = () => undefined
  let locks = 0
  const il = createIdleLock({ idle: { onStateChanged: { addListener: (f) => { cb = f } } }, settings: { get: async (ks) => Object.fromEntries(ks.filter((k) => k in settings).map((k) => [k, settings[k]])) },
    pass: { state: async () => state, lock: async () => { locks++ } } })
  return { il, fire: cb, locks: () => locks }
}
test('screen lock locks an unlocked vault by default and with lockOnSleep on', async () => {
  for (const s of [{}, { lockOnSleep: true }]) { const r = rig(s); expect(await r.il.onState('locked')).toBe(true); expect(r.locks()).toBe(1) }
})
test('not with lockOnSleep off, not on idle or active, not when already locked', async () => {
  const off = rig({ lockOnSleep: false }); expect(await off.il.onState('locked')).toBe(false); expect(off.locks()).toBe(0)
  const on = rig({}); expect(await on.il.onState('idle')).toBe(false); expect(await on.il.onState('active')).toBe(false); expect(on.locks()).toBe(0)
  const l = rig({}, 'locked'); expect(await l.il.onState('locked')).toBe(false); expect(l.locks()).toBe(0)
})
