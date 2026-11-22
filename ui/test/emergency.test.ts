import { expect, test } from 'bun:test'
import { canOpen, confirmWithSafety } from '../src/app/emergency.ts'
import { emergencyConfirm, emergencyInvite, emergencyList } from '../src/pass/emergency.ts'

const spy = () => { const calls: unknown[][] = []; return { calls, pass: { emergencyConfirm: async (...a: unknown[]) => { calls.push(a) } } } }

test('UI confirm is refused until the number was shown, matched, and its key fingerprint is known', async () => {
  for (const [seen, ok, fp] of [[false, false, 'fp'], [false, true, 'fp'], [true, false, 'fp'], [true, true, '']] as const) {
    const s = spy()
    await expect(confirmWithSafety(s.pass, 'g1', seen, ok, fp)).rejects.toThrow()
    expect(s.calls).toEqual([])
  }
  const s = spy()
  await confirmWithSafety(s.pass, 'g1', true, true, 'fp1')
  expect(s.calls).toEqual([['g1', true, 'fp1', undefined]])
})

/** A core whose wasm session logs every call, with a KV that holds the sealed pin blob. */
function fake(opts: { rows?: unknown[]; email?: string } = {}) {
  const log: string[] = []
  const kv: Record<string, unknown> = { peers: { me: 'blob' } }
  let dirty = false
  const s = {
    ownUserId: async () => 'me', peersSaved: () => { dirty = false },
    peersClear: () => { log.push('clear') }, peersLoad: (b: string) => { log.push('load:' + b) }, peersDirty: () => dirty, peersBlob: () => 'new',
    peersList: () => [{ email: 'bob@x.nl', user_id: 'u2' }],
    peerRepin: async (e: string, u: string, c: boolean, f: string) => { log.push(`repin:${e}:${u}:${c}:${f}`) },
    emergencyConfirm: async (id: string, c: boolean, f: string) => { log.push(`confirm:${id}:${c}:${f}`); dirty = true },
    emergencyInvite: async () => { rows.push({ id: 'new1', email: '', mine: true, wait_days: 7, status: 'invited' }) },
    emergencyList: async () => rows,
  }
  const rows: unknown[] = [...(opts.rows ?? [])]
  const core = { s: () => s, email: async () => opts.email ?? 'me@x.nl',
    env: { local: { get: async (k: string[]) => Object.fromEntries(k.map((x) => [x, kv[x]])), set: async (o: Record<string, unknown>) => { Object.assign(kv, o); log.push('save') } } } } as never
  return { core, log, kv }
}

test('confirm loads the pin store first, passes compared + key fingerprint, and saves the pins after', async () => {
  const f = fake()
  await emergencyConfirm(f.core, 'g1', true, 'fp9')
  expect(f.log).toEqual(['clear', 'load:blob', 'confirm:g1:true:fp9', 'save'])
})

test('confirm with a repin pins the new key before sealing', async () => {
  const f = fake()
  await emergencyConfirm(f.core, 'g1', true, 'fp2', 'Bob@x.nl')
  expect(f.log.slice(2, 4)).toEqual(['repin:bob@x.nl:u2:true:fp2', 'confirm:g1:true:fp2'])
})

test('the pass layer refuses confirm without the explicit match or fingerprint', async () => {
  const f = fake()
  await expect(emergencyConfirm(f.core, 'g1', false, 'fp')).rejects.toThrow()
  await expect(emergencyConfirm(f.core, 'g1', true, '')).rejects.toThrow()
  expect(f.log).toEqual([])
})

test('inviting your own address is refused; a typed address stays on the pending row', async () => {
  const f = fake()
  await expect(emergencyInvite(f.core, 'ME@x.nl', 7)).rejects.toThrow()
  await emergencyInvite(f.core, ' Anna@x.nl ', 7)
  expect((await emergencyList(f.core))[0]!.email).toBe('anna@x.nl')
})

test('times come from the server fields and the open button waits for release', () => {
  const now = 1_000_000_000_000
  const g = { state: 'requested', waitDays: 7, releaseAt: now + 5000, mailPending: false }
  expect(canOpen(g, now)).toBe(false)
  expect(canOpen({ ...g, releaseAt: now - 1 }, now)).toBe(true)
  expect(canOpen({ ...g, releaseAt: now - 1, mailPending: true }, now)).toBe(false)
  expect(canOpen({ ...g, state: 'released' }, now)).toBe(true)
  expect(canOpen({ ...g, state: 'active' }, now)).toBe(false)
})
