// Task 126: offline snapshot. Written after a sync, read-only list after an offline unlock, gone on sign-out.
import { expect, test, type Page } from '@playwright/test'
import { createItem, inShell, lockNow, rnd, signUpWithVault, unlockWithPassword } from './lib/app.ts'
import { t } from './lib/t.ts'

const kvKeys = (page: Page) => page.evaluate(() => new Promise<string[]>((res, rej) => {
  const r = indexedDB.open('bb-pass')
  r.onerror = () => rej(r.error)
  r.onsuccess = () => { const q = r.result.transaction('kv').objectStore('kv').getAllKeys(); q.onsuccess = () => res(q.result.map(String)) }
}))

test('offline unlock shows the read-only snapshot list (126)', async ({ page, context }) => {
  const a = await signUpWithVault(page)
  const title = 'off-' + rnd()
  await createItem(page, 'shell.new.login', title)
  // An online lock/unlock syncs again, so the snapshot holds the new item.
  await lockNow(page)
  await unlockWithPassword(page, a.password)
  await expect.poll(() => kvKeys(page)).toContain('snapshot')
  await lockNow(page)
  await context.setOffline(true)
  await unlockWithPassword(page, a.password)
  await expect(page.getByRole('status').filter({ hasText: /Read-only, last synced/ })).toBeVisible()
  await expect(inShell(page)).toBeVisible()
  await expect(page.getByText(title).first()).toBeVisible()
  await context.setOffline(false)
})

test('sign-out removes the snapshot (126)', async ({ page }) => {
  const a = await signUpWithVault(page)
  await expect.poll(() => kvKeys(page)).toContain('snapshot')
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.signOut') }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: t('account.security.signout'), exact: true }).click()
  await expect(page.getByRole('button', { name: t('auth.welcome.signin') })).toBeVisible()
  expect(await kvKeys(page)).not.toContain('snapshot')
})
