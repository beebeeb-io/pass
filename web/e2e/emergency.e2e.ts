// pf-204: emergency access needs the safety-number compare before the grantor's confirm sends anything, and the wait only shows a
// date once the request mail was accepted for delivery (release_at exists); until then both sides say the mail is pending.
import { expect, test } from '@playwright/test'
import { newUser, openTool, rnd, signUpWithVault, unlockWithPassword, createItem } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

test('emergency: confirm needs the compare; a request says "waiting for the mail" until release_at, then the date (pf-204)', async ({ page, browser }) => {
  const a = await signUpWithVault(page, 'Legacy')
  await createItem(page, 'shell.new.note', 'legacy-' + rnd())
  const b = await newUser(browser)
  const bAcct = await signUpWithVault(b.page, 'Mine')
  await openTool(page, 'shell.emergency')
  await page.getByRole('button', { name: t('emergency.add') }).click()
  await page.getByLabel(t('emergency.email')).fill(bAcct.email)
  await page.getByRole('button', { name: tx('emergency.waitOpt', { n: 7 }), exact: true }).click()
  await page.getByRole('button', { name: t('emergency.invite') }).click()
  await expect(page.getByText(t('emergency.invited'))).toBeVisible()
  await openTool(b.page, 'shell.emergency')
  await b.page.getByRole('button', { name: t('emergency.accept'), exact: true }).first().click()
  await expect(b.page.getByText(t('emergency.accepted'))).toBeVisible()
  // grantor: Confirm stays off until the 60 digits are shown and ticked
  await page.reload()
  await unlockWithPassword(page, a.password)
  await openTool(page, 'shell.emergency')
  await page.getByRole('button', { name: bAcct.email }).first().click()
  const confirmBtn = page.getByRole('button', { name: t('emergency.confirm'), exact: true })
  await expect(confirmBtn).toBeDisabled()
  const groups = page.locator('.shr-groups').first()
  await expect(groups).toBeVisible()
  expect(((await groups.textContent()) ?? '').replace(/\D/g, '')).toHaveLength(60)
  await expect(confirmBtn).toBeDisabled() // shown but not yet ticked
  await page.getByLabel(t('emergency.safety.matches')).check()
  await confirmBtn.click()
  await expect(page.getByText(t('emergency.confirmed', { email: bAcct.email }))).toBeVisible()
  // grantee requests; the request line is either "mail pending" or the dated line, never a date without release_at
  await b.page.reload()
  await unlockWithPassword(b.page, bAcct.password)
  await openTool(b.page, 'shell.emergency')
  await b.page.getByRole('button', { name: a.email }).first().click()
  await b.page.getByRole('button', { name: t('emergency.request') }).click()
  const pending = b.page.getByText(t('emergency.mailPending'))
  const dated = b.page.getByText(/^Request mailed to .* on .*; opens on /)
  await expect(pending.or(dated)).toBeVisible()
  // the date shows once the server marked the mail as delivered (poll by reloading)
  for (let i = 0; i < 30 && !(await dated.isVisible().catch(() => false)); i++) {
    await b.page.waitForTimeout(2000)
    await b.page.reload()
    await unlockWithPassword(b.page, bAcct.password)
    await openTool(b.page, 'shell.emergency')
    await b.page.getByRole('button', { name: a.email }).first().click()
  }
  await expect(dated).toBeVisible()
  await expect(pending).toHaveCount(0)
  await b.ctx.close()
})
