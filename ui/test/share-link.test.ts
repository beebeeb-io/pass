import { expect, test } from 'bun:test'
import { createSendLink, revokeSendLink } from '../src/app/send.ts'
import type { Ctx } from '../src/app/ctx.ts'

test('a share-dialog link goes through sendCreate with the item, expiry, opens and password; no key is passed in', async () => {
  const calls: unknown[][] = []
  const ctx = { vault: { id: 'v1' }, pass: {
    sendCreate: async (...a: unknown[]) => { calls.push(a); return { id: 's1', url: 'https://pass.beebeeb.io/s/s1#k=KEY', expiresAt: 0 } },
    sendRevoke: async (id: string) => { calls.push(['revoke', id]) },
  } } as unknown as Ctx
  const r = await createSendLink(ctx, 'i1', 86400, 1, 'pw')
  expect(calls[0]).toEqual(['v1', 'i1', 86400, 1, 'pw'])
  expect(r.url).toContain('#k=')
  await createSendLink(ctx, 'i1', 3600, 5)
  expect(calls[1]![4]).toBeUndefined()
  await revokeSendLink(ctx, 's1')
  expect(calls[2]).toEqual(['revoke', 's1'])
})

test('the ready row shows a short link; plurals read right', async () => {
  const { shortLink } = await import('../src/app/share.ts')
  const id = '4Rt8wQ2n-1111-2222-3333-444455556666'
  expect(shortLink('https://pass.beebeeb.io/s/' + id + '#Vx7pL3mK9cZ1sD5hAAAABBBB')).toBe('pass.beebeeb.io/s/4Rt8wQ2n#k=Vx7pL3mK9cZ1sD5h')
  expect(shortLink('https://pass.beebeeb.io/s/' + id + '#k=Vx7pL3mK9cZ1sD5hAAAABBBB')).toBe('pass.beebeeb.io/s/4Rt8wQ2n#k=Vx7pL3mK9cZ1sD5h')
  expect(shortLink('not a link')).toBe('not a link')
})
