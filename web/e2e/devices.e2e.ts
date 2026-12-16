// Tasks 63, 67: web-to-web device link (typed code), revoke another session, delete account.
import { expect, test } from '@playwright/test'
import { gotoSettings, inShell, newUser, signUpWithVault, signIn, openSignIn } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

test('device link: B shows a code, A approves it, B unlocks without the phrase (63)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  await b.page.goto('/')
  await b.page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  // The signed-in link (the phrase screen's "approve from another device"): B signs in with email + password first, then shows the code.
  await b.page.getByLabel(t('auth.field.email')).fill(a.email)
  await b.page.getByLabel(tx('auth.field.password')).fill(a.password)
  await b.page.getByRole('button', { name: t('auth.signin.submit'), exact: true }).click()
  await b.page.getByRole('button', { name: t('auth.phrase.approve') }).click()
  const code = (await b.page.getByLabel(t('link.code')).or(b.page.locator('[aria-label="' + t('link.code') + '"]')).first().innerText()).replace(/[^A-Z0-9]/gi, '')
  expect(code).toHaveLength(8)
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.approve') }).click()
  await page.getByLabel(t('approve.codeLabel')).fill(code)
  await page.getByRole('button', { name: t('approve.continue') }).click()
  await page.getByRole('button', { name: t('approve.approve') }).click()
  await expect(page.getByRole('dialog').getByText(t('approve.doneTitle'))).toBeVisible() // the card is a dialog now, its title is not a heading
  await expect(b.page.getByRole('heading', { name: t('link.approvedTitle') })).toBeVisible({ timeout: 60_000 })
  await b.page.getByLabel(tx('link.password')).fill(a.password)
  await b.page.getByRole('button', { name: t('link.open') }).click()
  await expect(inShell(b.page)).toBeVisible({ timeout: 60_000 })
  await b.ctx.close()
})

test('revoking another session signs that browser context out (67)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  await signIn(b.page, a, { restore: true })
  await gotoSettings(page, t('settings.nav.devices'))
  await page.getByRole('button', { name: t('account.devices.signOut') }).first().click()
  await page.getByRole('button', { name: t('account.devices.signOut') }).last().click()
  // A reload locks the vault; unlocking (or the first request after it) is what finds out the session is gone.
  await expect(async () => {
    await b.page.reload()
    const pw = b.page.getByLabel(t('lockscreen.password'), { exact: true })
    const ended = b.page.getByLabel(t('auth.field.email')).or(b.page.getByText(t('lockscreen.endedTitle')))
    await pw.or(ended).first().waitFor({ timeout: 15_000 }) // isVisible() does not wait: on Firefox the lock screen renders after the reload settles
    if (await pw.isVisible()) {
      await pw.fill(a.password)
      await b.page.getByRole('button', { name: t('lockscreen.unlock'), exact: true }).click()
    }
    await expect(b.page.getByLabel(t('auth.field.email')).or(b.page.getByText(t('lockscreen.endedTitle')))).toBeVisible({ timeout: 10_000 })
  }).toPass({ timeout: 90_000 })
  await b.ctx.close()
})

test('delete account on a throwaway account (67)', async ({ page }) => {
  const a = await signUpWithVault(page)
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.account') }).click()
  await gotoSettings(page, t('settings.nav.security'))
  await page.getByRole('button', { name: t('account.delete.title') }).click()
  await page.getByRole('button', { name: t('account.delete.continue') }).click()
  await page.getByLabel(t('account.delete.typeLabel'), { exact: true }).fill(t('account.delete.word'))
  await page.getByLabel(t('account.delete.understand')).check()
  await page.getByRole('button', { name: t('account.delete.action'), exact: true }).click()
  await page.getByLabel(t('account.delete.pwLabel'), { exact: true }).fill(a.password)
  await page.getByRole('button', { name: t('account.delete.action'), exact: true }).click()
  await expect(page.getByLabel(t('auth.field.email')).or(page.getByRole('button', { name: t('auth.welcome.signin') }))).toBeVisible({ timeout: 60_000 })
  await signInAfterDeleteRequest(page, a)
})
// Deleting is a request: the account is shredded only after the emailed link is confirmed, so signing in
// again still works. What the app must have done is wipe this browser: no sealed key, so it asks to set the device up.
async function signInAfterDeleteRequest(page: import('@playwright/test').Page, a: { email: string; password: string }) {
  await page.goto('/')
  await openSignIn(page)
  await page.getByLabel(t('auth.field.email')).fill(a.email)
  await page.getByLabel(tx('auth.field.password')).fill(a.password)
  await page.getByRole('button', { name: tx('auth.signin.submit') }).click()
  await expect(page.getByRole('heading', { name: t('auth.phrase.title') })).toBeVisible()
  await expect(inShell(page)).toHaveCount(0)
}
