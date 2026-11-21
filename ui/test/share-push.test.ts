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

const fake = (s: Record<string, unknown>) => ({ s: () => ({ peersClear() {}, peersLoad() {}, peersDirty: () => false, ...s }), env: { local: { get: async () => ({}), set: async () => {} } } }) as unknown as PassCore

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
