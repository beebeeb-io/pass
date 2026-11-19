// The one-time "fill passwords in your browser" step. Needs a web build with dummy PASS_EXT_CHROME_URL / _ID, e.g.
//   PASS_EXT_CHROME_URL=https://store.example/chrome PASS_EXT_CHROME_ID=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
// (without a URL the step is hidden by design, so these tests fail on a plain build). Local stack only.
import { expect, test, type Page } from '@playwright/test'
import { createFirstVault, gotoSettings, inShell, lockScreen, signIn, signUp, unlockWithPassword } from './lib/app.ts'
import { t as base } from './lib/t.ts'
import { en as ob } from '../../ui/src/i18n/onboard.ts' // lib/t.ts is not ours to extend

const t = (key: string, vars: Record<string, string> = {}) =>
  (key.startsWith('onboard.') ? ob[key]! : base(key)).replace(/\{(\w+)\}/g, (_, k: string) => vars[k] ?? `{${k}}`)

const STORE = /store\.example\/chrome/
const step = (p: Page) => p.getByRole('heading', { name: t('onboard.title') })

// Headless Chromium reports the brand "Chromium"; present it as Chrome so the browser rule has something to match.
test.beforeEach(async ({ context }) => {
  await context.addInitScript(() => {
    Object.defineProperty(navigator, 'userAgentData', { configurable: true, get: () => ({ brands: [{ brand: 'Not.A/Brand' }, { brand: 'Chromium' }, { brand: 'Google Chrome' }], mobile: false, platform: 'Linux' }) })
  })
  await context.route(STORE, (r) => r.fulfill({ status: 200, contentType: 'text/html', body: '<title>store</title>' }))
})

test('after sign-up the step shows; Not now opens the vault and it never comes back', async ({ page }) => {
  const a = await signUp(page)
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await expect(step(page)).toBeVisible()
  await expect(page.getByRole('button', { name: t('onboard.install', { browser: t('onboard.browser.chrome') }) })).toBeVisible()
  await page.getByRole('button', { name: t('onboard.later') }).click()
  await createFirstVault(page) // the vault, not the step
  await expect(step(page)).toHaveCount(0)

  await page.reload() // a reload lands on the lock screen; unlocking goes straight to the vault
  await expect(lockScreen(page)).toBeVisible()
  await expect(step(page)).toHaveCount(0)
  await unlockWithPassword(page, a.password)
  await expect(step(page)).toHaveCount(0)

  // Sign out and in again: the answer belongs to the device, not the account session.
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.signOut') }).click()
  await expect(page.getByLabel(t('auth.field.email')).or(page.getByRole('button', { name: t('auth.welcome.signin') }))).toBeVisible()
  await signIn(page, a, { restore: true })
  await expect(inShell(page)).toBeVisible()
  await expect(step(page)).toHaveCount(0)

  // Settings still has the link, and it opens the store.
  await gotoSettings(page)
  const popup = page.waitForEvent('popup')
  await page.getByRole('button', { name: t('settings.ext.install') }).click()
  expect(await (await popup).url()).toMatch(STORE)
})

test('Install opens the store in a new tab, then continues to the vault', async ({ page }) => {
  await signUp(page)
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  const popup = page.waitForEvent('popup')
  await page.getByRole('button', { name: t('onboard.install', { browser: t('onboard.browser.chrome') }) }).click()
  expect(await (await popup).url()).toMatch(STORE)
  await expect(page.getByLabel(t('vaults.none.name'))).toBeVisible()
  await expect(step(page)).toHaveCount(0)
})

test('an account without Pass (403) gets the not-enabled screen, never the step', async ({ page }) => {
  await page.route('**/api/v1/pass/**', (r) => r.fulfill({ status: 403, contentType: 'application/json', body: JSON.stringify({ error: 'pass_not_enabled', message: "Pass isn't enabled for your account yet." }) }))
  await signUp(page)
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await expect(page.getByRole('heading', { name: /isn't enabled for your account/ })).toBeVisible()
  await expect(step(page)).toHaveCount(0)
})
