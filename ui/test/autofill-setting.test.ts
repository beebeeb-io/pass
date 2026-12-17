import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { AUTOFILL_DEFAULT, getSetting, normAutofill, setNeverOffer, setSetting } from '../src/pass/settings.ts'
import type { Env } from '../src/pass/types.ts'
import { allowed } from '../../web/src/store.ts'

function core() {
  const kv: Record<string, unknown> = {}
  const env = { local: { get: async (ks: string[]) => Object.fromEntries(ks.filter((k) => k in kv).map((k) => [k, kv[k]])),
    set: async (o: Record<string, unknown>) => { Object.assign(kv, o) }, remove: async () => {} }, scheduleLock() {}, cancelLock() {} } as unknown as Env
  return { c: new PassCore(env), kv }
}

test('normAutofill: junk is the default; fields are kept', () => {
  expect(normAutofill(undefined)).toEqual(AUTOFILL_DEFAULT)
  expect(normAutofill({ enabled: false, offerSave: 'x', never: ['B.com', 3, 'a.com'] })).toEqual({ ...AUTOFILL_DEFAULT, enabled: false, never: ['a.com', 'b.com'] })
})
test('older stored autofill (three fields) gains the new ones on, and each new switch round-trips', async () => {
  const { c, kv } = core()
  kv.autofill = { enabled: false, offerSave: true, never: [] }
  expect(await getSetting(c, 'autofill')).toEqual({ ...AUTOFILL_DEFAULT, enabled: false })
  await setSetting(c, 'autofill', { ...AUTOFILL_DEFAULT, fillOnClick: false, suggestOtp: false, offerUpdate: false })
  expect(await getSetting(c, 'autofill')).toMatchObject({ fillOnClick: false, suggestOtp: false, offerUpdate: false })
})
test('autofill sets and reads back under KV key `autofill`; never-offer mirrors into it', async () => {
  const { c, kv } = core()
  expect(await getSetting(c, 'autofill')).toEqual(AUTOFILL_DEFAULT)
  const want = { ...AUTOFILL_DEFAULT, enabled: false, offerSave: false, never: ['x.com'] }
  await setSetting(c, 'autofill', want)
  expect(kv.autofill).toEqual(want)
  expect(await getSetting(new PassCore(c.env), 'autofill')).toEqual(want)
  await setNeverOffer(c, 'y.com', true)
  expect((await getSetting(c, 'autofill')).never).toEqual(['y.com'])
  expect(allowed('autofill')).toBe(true)
})
