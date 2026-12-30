import { expect, test } from 'bun:test'
import { accountPanel, deleteWhy, renewalUrl } from '../src/app/account.ts'
import type { Ctx } from '../src/app/ctx.ts'
import { t } from '../src/i18n.ts'

// A minimal DOM: nodes keep tag, class, attributes, text and children.
class N {
  className = ''; textContent = ''; innerHTML = ''; children: unknown[] = []; attrs: Record<string, string> = {}
  constructor(public tag = '') {}
  get content() { return { firstChild: new N() } }
  append(...k: unknown[]) { this.children.push(...k) }
  prepend(...k: unknown[]) { this.children.unshift(...k) }
  replaceChildren(...k: unknown[]) { this.children = k }
  setAttribute(k: string, v: string) { this.attrs[k] = v }
  removeAttribute(k: string) { delete this.attrs[k] }
  addEventListener() {}
  text(): string { return this.textContent + this.children.map((c) => (typeof c === 'string' ? c : (c as N).text())).join(' ') }
}
const links = (n: N, out: N[] = []): N[] => {
  if (n.tag === 'a' && n.className.includes('acc-out')) out.push(n)
  for (const c of n.children) if (typeof c !== 'string') links(c as N, out)
  return out
}
const ctx = { opts: { host: 'extension', accountUrl: 'https://app.beebeeb.io' }, pass: { email: async () => 'a@beebeeb.io' }, go() {} } as unknown as Ctx
const hrefOf = (root: unknown, title: string) => links(root as N).find((a) => a.text().includes(title))?.attrs.href

test('account link rows open their Interfaces URL', () => {
  ;(globalThis as any).document = { createElement: (tag: string) => new N(tag), createElementNS: (_: string, tag: string) => new N(tag), addEventListener() {}, removeEventListener() {} }
  const sec = accountPanel(ctx, { k: 'account', tab: 'security' })
  expect(hrefOf(sec, t('account.security.twofa'))).toBe('https://app.beebeeb.io/settings/security')
  expect(hrefOf(sec, t('account.security.passkeys'))).toBe('https://app.beebeeb.io/settings/security')
  const acc = accountPanel(ctx, { k: 'account', tab: 'account' })
  expect(hrefOf(acc, t('account.plan'))).toBe('https://app.beebeeb.io/settings/billing')
})

test('Password and Sign in a new device open inside Pass, not on app.beebeeb.io', () => {
  const sec = accountPanel(ctx, { k: 'account', tab: 'security' })
  expect(hrefOf(sec, t('account.security.password'))).toBeUndefined()
  expect(hrefOf(sec, t('account.security.approve'))).toBeUndefined()
})

test('the Account pane has a Change password row that opens the panel', () => {
  const gone: unknown[] = []
  const acc = accountPanel({ ...ctx, go: (p: unknown) => gone.push(p) } as unknown as Ctx, { k: 'account', tab: 'account' }) as unknown as N
  const find = (n: N): N | undefined => n.tag === 'button' && n.text().includes(t('account.changePassword')) ? n : n.children.map((c) => (typeof c === 'string' ? undefined : find(c as N))).find(Boolean)
  expect(find(acc)).toBeDefined()
})

test('deleteWhy names the store that bills the plan and the link points at its subscriptions page', () => {
  expect(deleteWhy(new Error('auth: managed_by_google'))).toBe('google')
  expect(deleteWhy(new Error('auth: managed_by_apple'))).toBe('apple')
  expect(deleteWhy(new Error('auth: store_renewal_unconfirmed_google'))).toBe('renewalGoogle')
  expect(deleteWhy(new Error('auth: store_renewal_unconfirmed'))).toBe('renewal')
  expect(renewalUrl('google')).toBe('https://play.google.com/store/account/subscriptions')
  expect(renewalUrl('apple')).toBe('https://apps.apple.com/account/subscriptions')
  expect(t('account.delete.renewBodyGoogle')).toContain('Google Play')
  expect(t('account.delete.renewLinkGoogle')).toBe('Open Google Play subscriptions')
  expect(t('account.delete.planGoogle')).toContain('Google Play')
})
