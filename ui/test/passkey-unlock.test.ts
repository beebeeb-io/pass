import { expect, test } from 'bun:test'
import { PassCore } from '../src/pass/core.ts'
import { enrollPasskey, unlockWithPasskey, lockInfo, passkeyEnrollBegin, passkeyEnrollFinish, passkeyUnlockBegin, passkeyUnlockFinish, PasskeyUnavailable } from '../src/pass/lock.ts'
import type { Env, SessionLike } from '../src/pass/types.ts'

const PRF = new Uint8Array([9, 9, 9])
function setup(wa: any, kv: Record<string, any> = {}) {
  const d: Record<string, any> = { email: 'a@b.c', device_id: 'd', ...kv }
  const calls: any[] = []
  const fake = (): SessionLike => {
    let unlocked = true
    return {
      isUnlocked: () => unlocked, isSignedIn: () => true, lock: () => void (unlocked = false), signOut: () => void (unlocked = false), free: () => {},
      passkeyEnrollOptions: async () => '{"publicKey":{"enroll":1}}',
      passkeyUnlockOptions: (id: string) => { calls.push(['opts', id]); return JSON.stringify({ publicKey: { allowCredentials: [id], extensions: { prf: { eval: { first: 'x' } } } } }) },
      passkeySeal: (prf: Uint8Array, id: string) => { calls.push(['seal', prf, id]); return { sealed: id } },
      passkeyUnlock: async (rec: unknown, prf: Uint8Array) => { calls.push(['unlock', rec, prf]) },
      sealSession: () => new Uint8Array([1]),
    } as unknown as SessionLike
  }
  const env = {
    local: { get: async (k: string[]) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i: any) => void Object.assign(d, i), remove: async (k: string[]) => void k.forEach((x) => delete d[x]) },
    fetch: (async () => new Response('{}')) as any, makeSession: async () => fake(), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    webauthn: wa,
  } as unknown as Env
  const core = new PassCore(env)
  core.session = fake()
  return { core, d, calls }
}
const cancelled = () => Object.assign(new Error('x'), { name: 'NotAllowedError' })

test('PRF at create: sealed and stored, no probe get', async () => {
  let gets = 0
  const { core, d, calls } = setup({ create: async () => ({ attestationJson: '', credentialId: 'c1', prf: PRF }), get: async () => { gets++; return {} } })
  await enrollPasskey(core)
  expect(gets).toBe(0)
  expect(calls[0]).toEqual(['seal', PRF, 'c1'])
  expect(d.passkey).toEqual({ record: { sealed: 'c1' }, credentialId: 'c1' })
})

test('prfEnabled without results: one probe get with the new id, then stored', async () => {
  let opts = ''
  const { core, d } = setup({ create: async () => ({ attestationJson: '', credentialId: 'c2', prfEnabled: true }), get: async (o: string) => { opts = o; return { assertionJson: '', prf: PRF } } })
  await enrollPasskey(core)
  expect(JSON.parse(opts).publicKey.allowCredentials).toEqual(['c2'])
  expect(d.passkey.credentialId).toBe('c2')
})

test('prfEnabled false: passkey_no_prf, nothing stored, no get', async () => {
  let gets = 0
  const { core, d } = setup({ create: async () => ({ attestationJson: '', credentialId: 'c3', prfEnabled: false }), get: async () => { gets++; return {} } })
  await expect(enrollPasskey(core)).rejects.toThrow('passkey_no_prf')
  expect(gets).toBe(0)
  expect(d.passkey).toBeUndefined()
})

test('probe get without PRF: passkey_no_prf, nothing stored', async () => {
  const { core, d } = setup({ create: async () => ({ attestationJson: '', credentialId: 'c4' }), get: async () => ({ assertionJson: '' }) })
  await expect(enrollPasskey(core)).rejects.toBeInstanceOf(PasskeyUnavailable)
  expect(d.passkey).toBeUndefined()
})

test('unlock options carry the PRF input and the stored credential id; PRF reaches passkeyUnlock', async () => {
  let opts = ''
  const kv = { passkey: { record: { r: 1 }, credentialId: 'stored' }, session: new Uint8Array([7]) }
  const { core, calls } = setup({ create: async () => ({}), get: async (o: string) => { opts = o; return { assertionJson: '', prf: PRF } } }, kv)
  core.session = undefined
  await unlockWithPasskey(core)
  const pk = JSON.parse(opts).publicKey
  expect(pk.allowCredentials).toEqual(['stored'])
  expect(pk.extensions.prf.eval.first).toBe('x')
  expect(calls).toContainEqual(['unlock', { r: 1 }, PRF])
  expect(core.session).toBeDefined()
})

test('NotAllowedError leaves KV and lock state unchanged', async () => {
  const kv = { passkey: { record: { r: 1 }, credentialId: 'stored' }, session: new Uint8Array([7]) }
  const a = setup({ create: async () => { throw cancelled() }, get: async () => { throw cancelled() } }, kv)
  const before = JSON.stringify(a.d)
  await expect(enrollPasskey(a.core)).rejects.toMatchObject({ name: 'NotAllowedError' })
  expect(JSON.stringify(a.d)).toBe(before)
  a.core.session = undefined
  await expect(unlockWithPasskey(a.core)).rejects.toMatchObject({ name: 'NotAllowedError' })
  expect(JSON.stringify(a.d)).toBe(before)
  expect(a.core.session).toBeUndefined()
})

test('split calls: begin default needs a stored credential', async () => {
  const { core } = setup({})
  await expect(passkeyUnlockBegin(core)).rejects.toThrow('passkey_not_set')
  expect(await passkeyEnrollBegin(core)).toContain('enroll')
  await passkeyEnrollFinish(core, 'z', PRF)
  expect(await passkeyUnlockBegin(core)).toContain('"z"')
  void passkeyUnlockFinish; void lockInfo
})
