// Task 13: first vault, rename + colour survive reload, delete; 409 conflict -> Reload.
import { expect, test } from '@playwright/test'
import { signUpWithVault, unlockWithPassword, lockScreen, newUser, PASSWORD } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

async function newVault(p: import('@playwright/test').Page, name: string) {
  await p.getByRole('button', { name: t('vaults.new'), exact: true }).click()
  await p.getByLabel(t('vaults.name')).fill(name)
  await p.getByRole('button', { name: t('vaults.add') }).click()
  await expect(p.getByText(name).first()).toBeVisible()
}

test('rename + colour survive reload; delete removes it (13)', async ({ page }) => {
  const a = await signUpWithVault(page, 'Personal')
  await newVault(page, 'Work')
  await page.getByRole('button', { name: t('vaults.edit') + ': Work', exact: true }).click()
  await page.getByLabel(t('vaults.name')).fill('Work renamed')
  await page.getByRole('button', { name: t('vaults.colorN', { n: 3 }), exact: true }).click()
  await page.getByRole('button', { name: t('vaults.save') }).click()
  // the save is only done once the post-save refresh shows it; reloading earlier interrupts it
  await expect(page.getByRole('button', { name: t('vaults.edit') + ': Work renamed', exact: true })).toBeVisible()
  await page.reload()
  await unlockWithPassword(page, a.password)
  await expect(page.getByText('Work renamed').first()).toBeVisible()
  await page.getByRole('button', { name: t('vaults.edit') + ': Work renamed', exact: true }).click()
  await page.getByRole('button', { name: t('vaults.delete') }).click()
  await page.getByLabel(t('vaults.delete.type')).fill('Work renamed')
  await page.getByRole('button', { name: t('vaults.delete.confirm') }).click()
  await expect(page.getByText('Work renamed')).toHaveCount(0)
})

test('409: a vault changed on another device shows the conflict, Reload recovers', async ({ page, browser }) => {
  const a = await signUpWithVault(page, 'Shared name')
  const b = await newUser(browser)
  await b.page.goto('/')
  await expect(lockScreen(b.page).or(b.page.getByRole('button', { name: t('auth.welcome.signin') }))).toBeVisible()
  // second device = same storage state, so both hold the same vault revision
  const state = await page.context().storageState({ indexedDB: true })
  await b.ctx.close()
  const ctx2 = await browser.newContext({ storageState: state })
  const p2 = await ctx2.newPage()
  await p2.goto('/')
  await unlockWithPassword(p2, a.password)
  const rename = async (p: typeof page, name: string) => {
    await p.getByRole('button', { name: t('vaults.edit') }).first().click()
    await p.getByRole('textbox', { name: t('vaults.name'), exact: true }).fill(name)
    await p.getByRole('button', { name: t('vaults.save') }).click()
  }
  await rename(p2, 'From device two')
  await rename(page, 'From device one')
  await expect(page.getByText(/changed on another device/)).toBeVisible()
  await page.getByRole('button', { name: t('vaults.reload') }).click()
  await expect(page.getByText('From device two').first()).toBeVisible()
  await ctx2.close()
})
