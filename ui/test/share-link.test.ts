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

// The share dialog has no DOM in bun test; these pin the guards in the source. The built dialog is proven by the 390px shots.
const src = async () => await Bun.file(new URL('../src/app/share.ts', import.meta.url)).text()

test('switching tabs redraws the link options only while no link was made in this dialog', async () => {
  const s = await src()
  expect(s).toContain("if (mode === 'link' && !linkMade) drawLink()")
  // made on create, cleared on revoke (so the options come back after a revoke)
  expect(s).toMatch(/linkMade = true\s+ready\(/)
  expect(s).toMatch(/revokeSendLink\(ctx, id\); linkMade = false/)
})

test('Revoke link asks first with the Send page confirm, and a cancel revokes nothing', async () => {
  const s = await src()
  const i = s.indexOf("revokeBtn.addEventListener('click'")
  const body = s.slice(i, i + 700)
  expect(body.indexOf('confirmDialog(')).toBeGreaterThan(-1)
  expect(body).toContain("t('send.revokeTitle')")
  expect(body).toContain('danger: true')
  expect(body.indexOf('confirmDialog(')).toBeLessThan(body.indexOf('revokeSendLink('))
  expect(body).toMatch(/if \(!await confirmDialog\([^\n]*\)\) return/)
})

test('the header Share button is hidden in Link mode', async () => {
  const s = await src()
  expect(s).toContain("ovEl?.classList.toggle('shr-linkmode', mode === 'link')")
  expect(await Bun.file(new URL('../styles/share.css', import.meta.url)).text()).toContain('.shr-linkmode .shr-hshare { display: none; }')
})

test('leaving asks about travel mode before the question', async () => {
  const s = await src()
  const body = s.slice(s.indexOf('async function leave(id'))
  const hidden = body.indexOf("toast(t('share.leave.hidden')")
  expect(hidden).toBeGreaterThan(-1)
  expect(hidden).toBeLessThan(body.indexOf('leaveDialog(nm'))
  // An answer that comes after a lock, or on another page, brings no question.
  expect(body.slice(hidden, body.indexOf('leaveDialog(nm'))).toContain('if (!root.isConnected) return')
})

test("the contact's number stands under its title", async () => {
  const css = await Bun.file(new URL('../styles/emergency.css', import.meta.url)).text()
  expect(css).toMatch(/\.em-info\.em-num \{[^}]*flex-direction: column/)
})
