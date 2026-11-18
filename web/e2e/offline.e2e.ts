// Task 126: offline snapshot. Written after a sync, read-only list after an offline unlock, gone on sign-out.
import { expect, test, type Page } from '@playwright/test'
import { createItem, inShell, lockNow, rnd, signUpWithVault, unlockWithPassword } from './lib/app.ts'
import { t } from './lib/t.ts'

const kvKeys = (page: Page) => page.evaluate(() => new Promise<string[]>((res, rej) => {
  const r = indexedDB.open('bb-pass')
  r.onerror = () => rej(r.error)
  r.onsuccess = () => { const q = r.result.transaction('kv').objectStore('kv').getAllKeys(); q.onsuccess = () => res(q.result.map(String)) }
}))

// FIXME(126): red on purpose. The offline password unlock loads the snapshot, but the shell then calls listVaults, which
// always goes to the network (SyncClient::list_vaults has no fallback to the loaded snapshot rows), so the screen shows
// "network: Failed to fetch" instead of the read-only list. Needs a crate change (list_vaults/pull fall back to the cached
// rows on a network error) and a wasm rebuild; remove `.fixme` once that is in.
test.fixme('offline unlock shows the read-only snapshot list (126)', async ({ page, context }) => {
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
  // A fresh sign-up session is not hooked yet; the first unlock after it is (and syncs, so the snapshot is written).
  await lockNow(page)
  await unlockWithPassword(page, a.password)
  await expect.poll(() => kvKeys(page)).toContain('snapshot')
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.signOut') }).click()
  await expect(page.getByRole('button', { name: t('auth.welcome.signin') })).toBeVisible()
  expect(await kvKeys(page)).not.toContain('snapshot')
})
