import { expect, test } from 'bun:test'
import { pushItemShares } from '../src/pass/share.ts'
import type { PassCore } from '../src/pass/core.ts'

const core = (push: () => Promise<number>) => ({ s: () => ({ pushItemShares: push }) }) as unknown as PassCore

test('a failed share push does not throw: the save stays a success and a warning comes back', async () => {
  const warn = await pushItemShares(core(async () => { throw new Error('network down') }), 'v', 'i')
  expect(warn).toContain('Saved, but the shared copies were not updated')
  expect(warn).toContain('network down')
})

test('a push that works returns no warning', async () => {
  expect(await pushItemShares(core(async () => 2), 'v', 'i')).toBeUndefined()
})

test('peerError parses the coded hand-over errors and ignores others', async () => {
  const { peerError } = await import('../src/pass/share.ts')
  expect(peerError(new Error('compare_required:{"digits":"123","key_fp":"ab"}'))).toEqual({ code: 'compare_required', digits: '123', keyFp: 'ab' })
  expect(peerError(new Error('peer_key_changed:{"old_digits":"1","new_digits":"2","new_key_fp":"cd"}'))).toEqual({ code: 'peer_key_changed', oldDigits: '1', newDigits: '2', newKeyFp: 'cd' })
  expect(peerError(new Error('http 400: nope'))).toBeUndefined()
})

const fake = (s: Record<string, unknown>) => ({ s: () => ({ ownUserId: async () => 'me', peersClear() {}, peersLoad() {}, peersDirty: () => false, peersSaved() {}, ...s }), env: { local: { get: async () => ({}), set: async () => {} } } }) as unknown as PassCore

test('invites: sender from the pin store, never an id; an invite not accepted here is not finished', async () => {
  const { invites } = await import('../src/pass/share.ts')
  const finished: string[] = []
  const list = await invites(fake({
    peersList: () => [{ email: 'a@x.eu', user_id: 'u1', key_fp: 'f', compared: false }],
    invites: async () => [
      { id: 'i1', vault_id: 'v', role: 'viewer', inviter_email: 'u1', inviter_id: 'u1', accepted_here: true, inviter_compared: false, status: 'pending' },
      { id: 'i2', vault_id: 'v', role: 'viewer', inviter_email: 'u9', inviter_id: 'u9', accepted_here: false, status: 'ready' },
      { id: 'i3', vault_id: 'v', role: 'viewer', inviter_email: 'u1', inviter_id: 'u1', accepted_here: true, status: 'ready' },
    ],
    finishInvite: async (id: string) => { finished.push(id) },
  }))
  expect(finished).toEqual(['i3'])
  expect(list.map((i) => [i.id, i.email, i.compared])).toEqual([['i1', 'a@x.eu', false], ['i2', '', false]])
})

test('removeMember returns the member item shares mapped for the revoke offer', async () => {
  const { removeMember } = await import('../src/pass/share.ts')
  const r = await removeMember(fake({ removeMember: async () => [{ share_id: 's', vault_id: 'v', item_id: 'i', role: 'viewer', status: 'active', recipient_id: 'u', recipient_email: 'b@x.eu', recipient_compared: true }] }), 'v', 'u')
  expect(r).toEqual([{ shareId: 's', vaultId: 'v', itemId: 'i', role: 'viewer', status: 'active', recipientId: 'u', recipientEmail: 'b@x.eu', recipientCompared: true }])
})

test('an item share a manager made from my vault comes through with sharedBy', async () => {
  const { myItemShares } = await import('../src/pass/share.ts')
  const base = { vault_id: 'v', item_id: 'i', role: 'viewer', status: 'active', recipient_id: 'u', recipient_email: 'b@x.eu', recipient_compared: true }
  const list = await myItemShares(fake({ myItemShares: async () => [{ ...base, share_id: 's1', shared_by: 'm1' }, { ...base, share_id: 's2' }] }))
  expect(list[0]!.sharedBy).toBe('m1')
  expect(list[1]!.sharedBy).toBeUndefined()
})

test('sharedItems maps the server created_at (seconds) to since (ms); none stays undefined', async () => {
  const { sharedItems } = await import('../src/pass/share.ts')
  const list = await sharedItems(fake({
    peersList: () => [],
    sharedItems: async () => [
      { share_id: 's1', vault_id: 'v', item_id: 'i1', role: 'viewer', from_id: 'u1', created_at: 1_700_000_000 },
      { share_id: 's2', vault_id: 'v', item_id: 'i2', role: 'viewer', from_id: 'u1' },
    ],
    openSharedItem: async () => ({ item: { title: 't' } }),
  }))
  expect(list[0]!.since).toBe(1_700_000_000_000)
  expect(list[1]!.since).toBeUndefined()
})

// pf-230: typed addresses, per-account peers, quiet polls, repin id
const kvCore = (s: Record<string, unknown>, store: Record<string, any>, opts: { failSet?: boolean; touch?: () => void; unlocked?: boolean } = {}) => {
  const sess = { isUnlocked: () => opts.unlocked !== false, ownUserId: async () => 'me', peersClear() {}, peersLoad() {}, peersDirty: () => true, peersBlob: () => 'BLOB', peersSaved() {}, ...s }
  return { session: sess, touch: () => opts.touch?.(), s() { opts.touch?.(); return sess }, email: async () => 'me@x.eu',
    env: { local: { get: async (k: string[]) => Object.fromEntries(k.filter((x) => x in store).map((x) => [x, store[x]])), set: async (o: any) => { if (opts.failSet) throw new Error('disk'); Object.assign(store, o) } } } } as unknown as PassCore
}

test('peers blob is kept per account: B never overwrites A', async () => {
  const { members } = await import('../src/pass/share.ts')
  const store: Record<string, any> = { peers: { A: 'blobA' } }
  let loadedBlob = ''
  const c = kvCore({ ownUserId: async () => 'B', members: async () => [], peersList: () => [], peersLoad: (b: string) => { loadedBlob = b } }, store)
  await members(c, 'v')
  expect(loadedBlob).toBe('') // A's pins are not loaded for B
  const { withPeers } = await import('../src/pass/share.ts')
  await withPeers(c, async () => {})
  expect(store.peers).toEqual({ A: 'blobA', B: 'BLOB' })
})

test('peersSaved only after a successful set; a failed set stays dirty', async () => {
  const { withPeers } = await import('../src/pass/share.ts')
  let saved = 0
  const bad = kvCore({ ownUserId: async () => 'u-fail', peersSaved: () => { saved++ } }, {}, { failSet: true })
  await withPeers(bad, async () => {})
  expect(saved).toBe(0)
  const ok = kvCore({ ownUserId: async () => 'u-ok', peersSaved: () => { saved++ } }, {})
  await withPeers(ok, async () => {})
  expect(saved).toBe(1)
})

test('a busy session is rethrown, not read as an empty store', async () => {
  const { withPeers } = await import('../src/pass/share.ts')
  const c = kvCore({ ownUserId: async () => 'u-busy', peersLoad: () => { throw new Error('recursive use of an object detected') } }, { peers: { 'u-busy': 'x' } })
  await expect(withPeers(c, async () => {})).rejects.toThrow(/recursive use/)
})

test('quiet polls do not touch the idle timer', async () => {
  const { members, invites, vaultInvites } = await import('../src/pass/share.ts')
  let touched = 0
  const c = kvCore({ ownUserId: async () => 'u-quiet', members: async () => [], invites: async () => [], vaultInvites: async () => [], peersList: () => [] }, {}, { touch: () => { touched++ } })
  await members(c, 'v', true); await invites(c, true); await vaultInvites(c, 'v', true)
  expect(touched).toBe(0)
  await members(c, 'v')
  expect(touched).toBe(1)
  await expect(members(kvCore({}, {}, { unlocked: false }), 'v', true)).rejects.toThrow('locked')
})

test('approveInvite uses the typed address of the invite; repin uses the id the changed-key error carried', async () => {
  const { approveInvite } = await import('../src/pass/share.ts')
  const calls: any[] = []
  const store = { inviteEmails: { i1: 'Bob@x.eu' } }
  let n = 0
  const c = kvCore({ ownUserId: async () => 'u-ap', peersList: () => [{ email: 'bob@x.eu', user_id: 'OLD', key_fp: 'f', compared: true }],
    approveInvite: async (...a: any[]) => { calls.push(['approve', a[2]]); if (n++ === 0) throw new Error('peer_key_changed:{"user_id":"NEW","old_digits":"1","new_digits":"2","new_key_fp":"k"}') },
    peerRepin: async (...a: any[]) => { calls.push(['repin', a[1]]) } }, store)
  await expect(approveInvite(c, 'v', 'i1', '')).rejects.toThrow(/peer_key_changed/)
  await approveInvite(c, 'v', 'i1', '', { keyFp: 'k', repinUserId: true })
  expect(calls).toEqual([['approve', 'bob@x.eu'], ['repin', 'NEW'], ['approve', 'bob@x.eu']])
})

test('peerError carries the user id', async () => {
  const { peerError } = await import('../src/pass/share.ts')
  expect(peerError(new Error('peer_key_changed:{"user_id":"U","old_digits":"","new_digits":"2","new_key_fp":"c"}'))).toMatchObject({ userId: 'U' })
})

test('emergencyConfirm repins the id the changed-key error carried', async () => {
  const { emergencyConfirm } = await import('../src/pass/emergency.ts')
  const calls: string[] = []
  let n = 0
  const c = kvCore({ ownUserId: async () => 'u-em', peersList: () => [{ email: 'g@x.eu', user_id: 'OLD' }],
    emergencyConfirm: async () => { if (n++ === 0) throw new Error('peer_key_changed:{"user_id":"NEW","old_digits":"","new_digits":"2","new_key_fp":"k"}') },
    peerRepin: async (_e: string, id: string) => { calls.push(id) } }, {})
  await expect(emergencyConfirm(c, 'g-chg', true, 'k')).rejects.toThrow(/peer_key_changed/)
  await emergencyConfirm(c, 'g-chg', true, 'k', 'g@x.eu')
  expect(calls).toEqual(['NEW'])
})

test('quiet myItemShares and the Pass wrappers do not touch the idle timer', async () => {
  const { myItemShares } = await import('../src/pass/share.ts')
  let touched = 0
  const c = kvCore({ ownUserId: async () => 'u-q2', myItemShares: async () => [] }, {}, { touch: () => { touched++ } })
  await myItemShares(c, true)
  expect(touched).toBe(0)
  await myItemShares(c)
  expect(touched).toBe(1)
})

test('a person whose number was compared is marked', async () => {
  const { members } = await import('../src/pass/share.ts')
  const list = await members(kvCore({
    ownUserId: async () => 'u-cmp',
    peersList: () => [{ email: 'a@x.eu', user_id: 'u1', key_fp: 'f', compared: true }, { email: 'b@x.eu', user_id: 'u2', key_fp: 'g', compared: false }],
    members: async () => [{ user_id: 'u1', role: 'viewer' }, { user_id: 'u2', role: 'viewer' }, { user_id: 'u3', role: 'viewer' }],
  }, {}), 'v')
  expect(list.map((m) => [m.userId, m.compared])).toEqual([['u1', true], ['u2', false], ['u3', false]])
})
