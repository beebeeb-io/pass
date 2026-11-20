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
  expect(normAutofill({ enabled: false, offerSave: 'x', never: ['B.com', 3, 'a.com'] })).toEqual({ enabled: false, offerSave: true, never: ['a.com', 'b.com'] })
})
test('autofill sets and reads back under KV key `autofill`; never-offer mirrors into it', async () => {
  const { c, kv } = core()
  expect(await getSetting(c, 'autofill')).toEqual(AUTOFILL_DEFAULT)
  await setSetting(c, 'autofill', { enabled: false, offerSave: false, never: ['x.com'] })
  expect(kv.autofill).toEqual({ enabled: false, offerSave: false, never: ['x.com'] })
  expect(await getSetting(new PassCore(c.env), 'autofill')).toEqual({ enabled: false, offerSave: false, never: ['x.com'] })
  await setNeverOffer(c, 'y.com', true)
  expect((await getSetting(c, 'autofill')).never).toEqual(['y.com'])
  expect(allowed('autofill')).toBe(true)
})
