// pf-208 proof: a password-protected Send link shows the password prompt (not "Could not open"), opens with the right password,
// refuses a wrong one.
import { expect, test } from '@playwright/test'
import { createItem, newUser, openItem, rnd, signUpWithVault } from './lib/app.ts'
import { t } from './lib/t.ts'

test('password-protected Send: prompt, wrong password refused, right password opens (208)', async ({ page, browser }) => {
  await signUpWithVault(page)
  const title = 'send-' + rnd()
  await createItem(page, 'shell.new.login', title, [[/^password/i, 'pw-' + rnd()]])
  await openItem(page, title)
  await page.locator('article.item button.more:visible').first().click()
  await page.getByRole('menuitem', { name: t('item.act.send'), exact: true }).click()
  await page.getByLabel(t('send.form.pwTitle')).check()
  await page.getByLabel(t('send.form.pwLabel'), { exact: true }).fill('x')
  await page.getByRole('button', { name: t('send.form.create') }).click()
  const url = await page.getByTestId('send-url').innerText()
  expect(url).toMatch(/\/s\/[^#\s]+#\S+/)

  const v = await newUser(browser)
  await v.page.goto(url.replace(/^https?:\/\/[^/]+/, ''))
  await expect(v.page.locator('#sv-pw')).toBeVisible({ timeout: 30_000 })
  await expect(v.page.getByText(t('send.view.error'), { exact: true })).toHaveCount(0)
  await v.page.locator('#sv-pw').fill('wrong')
  await v.page.locator('#sv-pw').press('Enter')
  await expect(v.page.getByText(t('send.view.pwWrong'))).toBeVisible()
  await v.page.locator('#sv-pw').fill('x')
  await v.page.locator('#sv-pw').press('Enter')
  await expect(v.page.getByRole('heading', { name: title })).toBeVisible({ timeout: 30_000 })
  await v.ctx.close()
})
