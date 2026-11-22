// Pass entitlement (closed beta): the Beta mark and the not-enabled screen. The local API runs with BB_PASS_FOR_ALL=1,
// so the real gate is open; the 403 is stubbed with the body the server really sends.
import { expect, test, type Page } from '@playwright/test'
import { lockScreen, signUp } from './lib/app.ts'
import { t as base } from './lib/t.ts'
import { en as ne } from '../../ui/src/i18n/notenabled.ts' // lib/t.ts is not ours to extend

const t = (key: string, vars?: Record<string, string>) =>
  key.startsWith('notenabled.') ? ne[key]!.replace(/\{(\w+)\}/g, (_, k: string) => vars![k]!) : base(key, vars as any)

const BODY = { error: 'pass_not_enabled', message: "Pass isn't enabled for your account yet." }
const refuse = (route: import('@playwright/test').Route) => route.fulfill({ status: 403, contentType: 'application/json', body: JSON.stringify(BODY) })
const notEnabled = (p: Page) => p.getByRole('heading', { name: t('notenabled.title') })

test('the Beta mark is not on the welcome and sign-in screens (it lives on the not-enabled screen only)', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: t('auth.welcome.title') })).toBeVisible()
  await expect(page.locator('.beta-pill')).toHaveCount(0)
  await page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  await expect(page.getByRole('heading', { name: t('auth.signin.title') })).toBeVisible()
  await expect(page.locator('.beta-pill')).toHaveCount(0)
})

test('sign-up completes with every Pass route refused, then Open Pass lands on the not-enabled screen', async ({ page }) => {
  await page.route('**/api/v1/pass/**', refuse)
  const a = await signUp(page) // account creation calls no Pass route; registerDevice swallows its 403
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await expect(notEnabled(page)).toBeVisible()
  await expect(page.getByText(t('notenabled.account', { email: a.email }))).toBeVisible()
  await expect(page.getByRole('button', { name: t('notenabled.check') })).toBeVisible()
})

test('a 403 on /pass/vaults shows the not-enabled screen, not an error; Sign out returns to welcome', async ({ page }) => {
  await signUp(page)
  await page.route('**/api/v1/pass/vaults', refuse)
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await expect(notEnabled(page)).toBeVisible()
  await expect(page.locator('.error')).toHaveCount(0)
  await page.getByRole('button', { name: t('notenabled.signout') }).click()
  await expect(page.getByRole('heading', { name: t('auth.welcome.title') })).toBeVisible()
})

test('Check again opens Pass once the account has it', async ({ page }) => {
  const acct = await signUp(page)
  await page.route('**/api/v1/pass/**', refuse)
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await expect(notEnabled(page)).toBeVisible()
  // Check again asks /v1/auth/me; the refused state must come from that answer, not from the screen that was already there.
  // The local API lists pass for everyone (BB_PASS_FOR_ALL), so the account that lacks it is stubbed in /me.
  const me = '**/api/v1/auth/me'
  await page.route(me, async (r) => {
    const res = await r.fetch({ headers: { ...r.request().headers(), 'accept-encoding': 'identity' } }) // Firefox sends a compressed body res.json() cannot read
    const body = (await res.json()) as Record<string, unknown>
    await r.fulfill({ response: res, json: { ...body, products: ['drive'] } })
  })
  const asked = page.waitForResponse((r) => r.url().endsWith('/v1/auth/me'))
  await page.getByRole('button', { name: t('notenabled.check') }).click()
  await asked
  await expect(page.getByText(t('notenabled.still'))).toBeVisible()
  await expect(notEnabled(page)).toBeVisible()
  await page.unroute(me)
  await page.unroute('**/api/v1/pass/**')
  await page.getByRole('button', { name: t('notenabled.check') }).click()
  // Not-enabled dropped the key, so Pass comes back locked: the password opens it again.
  await expect(lockScreen(page)).toBeVisible()
  await page.getByLabel(base('lockscreen.password')).fill(acct.password)
  await page.getByRole('button', { name: base('lockscreen.unlock') }).click()
  await expect(page.getByLabel(t('vaults.none.name'))).toBeVisible()
})
