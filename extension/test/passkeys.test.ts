import { expect, test } from 'bun:test'
import type { PasskeyRecord } from '../../ui/src/pass/types.ts'
import { PasskeyDecline, UV_FRESH_MS, createPasskey, getPasskey, uvPlan } from '../src/passkeys.ts'
import type { CreateRequest, PasskeyMatch, PasskeyProvider, PasskeyStore } from '../src/passkeys.ts'

// Double for the crate's wasm provider (no crypto here either): records the calls, answers canned shapes.
export function providerDouble() {
  const calls: { fn: string; req: string; origin: string; uv?: boolean }[] = []
  let n = 0
  const p: PasskeyProvider = {
    ready: async () => true,
    rpIdAllowed: async (rp, o) => { const h = new URL(o).hostname; return rp === h || h.endsWith(`.${rp}`) },
    async create(req, origin, now, uv) {
      calls.push({ fn: 'create', req, origin, uv })
      const r = JSON.parse(req) as CreateRequest
      const id = `cred${++n}`
      const record: PasskeyRecord = { id: `rec${n}`, rp_id: r.rp.id ?? new URL(origin).hostname, user_name: r.user.name, user_handle: r.user.id, credential_id: id, key: 'PKCS8', alg: -7, created: now }
      return { record, credential: { id, rawId: id, type: 'public-key', authenticatorAttachment: 'platform', response: { clientDataJSON: 'cd', attestationObject: 'ao' } } }
    },
    async get(rec, req, origin, uv) {
      calls.push({ fn: 'get', req, origin: `${origin}|${rec.id}`, uv })
      return { id: rec.credential_id, rawId: rec.credential_id, type: 'public-key', authenticatorAttachment: 'platform', response: { clientDataJSON: 'cd', signature: 'sig' } }
    },
  }
  return { p, calls }
}
const mem = (role = 'owner') => {
  const all: PasskeyMatch[] = [], saved: { vault: string; title: string }[] = []
  const store: PasskeyStore = {
    find: async (rp) => all.filter((m) => m.rec.rp_id === rp),
    writable: async () => (role === 'none' ? undefined : { id: 'v-w', name: 'Writable' }),
    save: async (vault, rec, title) => { saved.push({ vault, title }); all.push({ rec, title }) },
  }
  return { store, all, saved }
}
const origin = 'https://webauthn.test'
const req: CreateRequest = { challenge: 'AQID', rp: { id: 'webauthn.test', name: 'Test RP' }, user: { id: 'CQ', name: 'ann' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] }

test('create: crate does the work, record saved to the writable vault, title = rp name else host', async () => {
  const { p, calls } = providerDouble(), m = mem()
  const cred = await createPasskey(req, origin, p, m.store)
  expect(cred.id).toBe('cred1')
  expect(calls[0].fn).toBe('create'); expect(JSON.parse(calls[0].req)).toEqual(req)
  expect(m.saved).toEqual([{ vault: 'v-w', title: 'Test RP' }])
  await createPasskey({ ...req, rp: { id: 'webauthn.test' }, user: { id: 'CQ', name: 'bob' } }, origin, p, m.store)
  expect(m.saved[1].title).toBe('webauthn.test')
})

test('declines: foreign rp, excluded credential, no writable vault, no match', async () => {
  const { p, calls } = providerDouble(), m = mem()
  await expect(createPasskey({ ...req, rp: { id: 'evil.com' } }, origin, p, m.store)).rejects.toBeInstanceOf(PasskeyDecline)
  await expect(createPasskey(req, origin, p, mem('none').store)).rejects.toBeInstanceOf(PasskeyDecline)
  const reg = await createPasskey(req, origin, p, m.store)
  await expect(createPasskey({ ...req, excludeCredentials: [{ id: reg.id }] }, origin, p, m.store)).rejects.toBeInstanceOf(PasskeyDecline)
  expect(calls).toHaveLength(1) // nothing reached the crate after the first create
  await expect(getPasskey({ challenge: 'AA' }, 'https://other.test', p, m.store)).rejects.toBeInstanceOf(PasskeyDecline)
  await expect(getPasskey({ challenge: 'AA', rpId: 'webauthn.test', allowCredentials: [{ id: 'nope' }] }, origin, p, m.store)).rejects.toBeInstanceOf(PasskeyDecline)
})

test('get: allowCredentials filter, picked record is signed by the crate', async () => {
  const { p, calls } = providerDouble(), m = mem()
  const a = await createPasskey(req, origin, p, m.store)
  await createPasskey({ ...req, user: { id: 'Cg', name: 'bob' } }, origin, p, m.store)
  let seen: string[] = []
  const cred = await getPasskey({ challenge: 'AA', allowCredentials: [{ id: a.id }] }, origin, p, m.store, async (ms) => { seen = ms.map((x) => x.rec.credential_id); return ms[0].rec })
  expect(seen).toEqual([a.id]); expect(cred.response.signature).toBe('sig')
  expect(calls.at(-1)).toMatchObject({ fn: 'get', req: JSON.stringify({ challenge: 'AA', allowCredentials: [{ id: a.id }] }), origin: `${origin}|rec1` })
})

test('uvPlan: fresh unlock is verified, stale+required asks, stale otherwise proceeds unverified', () => {
  const now = 1_000_000
  expect(uvPlan('required', now - 1000, now)).toBe('verified')
  expect(uvPlan('discouraged', now - UV_FRESH_MS, now)).toBe('verified')
  expect(uvPlan('required', now - UV_FRESH_MS - 1, now)).toBe('ask')
  expect(uvPlan('required', undefined, now)).toBe('ask')
  expect(uvPlan('preferred', undefined, now)).toBe('unverified')
  expect(uvPlan(undefined, now - UV_FRESH_MS - 1, now)).toBe('unverified')
  expect(uvPlan('discouraged', undefined, now)).toBe('unverified')
})
