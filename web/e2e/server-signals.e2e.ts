// pf-225 proofs: Send 410 reasons show three distinct texts; a denied device link shows "Approval did not go through".
import { expect, test } from '@playwright/test'
import { newUser, signUpWithVault } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

for (const [reason, key] of [['used_up', 'usedUp'], ['expired', 'expired'], ['revoked', 'revoked']] as const) {
  test(`Send 410 reason ${reason} shows its own text (225)`, async ({ page }) => {
    await page.route('**/pass/send/**', (r) => r.fulfill({ status: 410, contentType: 'application/json',
      body: JSON.stringify({ error: 'gone', message: 'send expired or used up', reason }) }))
    await page.goto('/s/abc#' + 'A'.repeat(43))
    await expect(page.getByRole('heading', { name: t(`send.view.${key}`) })).toBeVisible({ timeout: 30_000 })
    await expect(page.getByText(t(`send.view.${key}Sub`))).toBeVisible()
  })
}

test('device link denied by the approver shows "Approval did not go through" (225)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  await b.page.goto('/')
  await b.page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  await b.page.getByLabel(t('auth.field.email')).fill(a.email)
  await b.page.getByLabel(tx('auth.field.password')).fill(a.password)
  await b.page.getByRole('button', { name: t('auth.signin.device') }).click()
  const code = (await b.page.locator('[aria-label="' + t('link.code') + '"]').first().innerText()).replace(/[^A-Z0-9]/gi, '')
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.approve') }).click()
  await page.getByLabel(t('approve.codeLabel')).fill(code)
  await page.getByRole('button', { name: t('approve.continue') }).click()
  await page.getByRole('button', { name: t('approve.deny') }).click()
  await expect(b.page.getByRole('heading', { name: t('link.deniedTitle') })).toBeVisible({ timeout: 60_000 })
  await expect(b.page.getByRole('button', { name: t('link.newCode') })).toBeVisible()
  await b.ctx.close()
})
