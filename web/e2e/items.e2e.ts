// Tasks 14, 15, 65, 73: view, copy, reveal, TOTP; create/edit/trash/restore; history restore.
import { expect, test } from '@playwright/test'
import { clipboard, createItem, openItem, rnd, signUpWithVault } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

const TOTP = 'JBSWY3DPEHPK3PXP'
test.beforeEach(async ({ context, browserName }) => {
  if (browserName === 'chromium') await context.grantPermissions(['clipboard-read', 'clipboard-write'])
})

test('login: copy, reveal, TOTP code (14)', async ({ page, browserName }) => {
  await signUpWithVault(page)
  const title = 'login-' + rnd()
  await createItem(page, 'shell.new.login', title, [[/username/i, 'ada'], [/^password/i, 'hunter2-' + title]])
  await page.getByRole('button', { name: t('item.edit'), exact: true }).click()
  await page.getByLabel(t('editor.totp')).fill(TOTP)
  await page.getByRole('button', { name: tx('editor.save') }).click()
  await openItem(page, title)
  await expect(page.getByText('hunter2-' + title)).toHaveCount(0)
  await page.getByRole('button', { name: t('item.reveal') }).first().click()
  await expect(page.getByText('hunter2-' + title)).toBeVisible()
  await expect(page.getByText(/^\d{3} ?\d{3}$/).first()).toBeVisible()
  if (browserName === 'chromium') {
    await page.getByRole('button', { name: t('item.copyCode') }).click()
    expect(await clipboard(page)).toMatch(/^\d{6}$/)
  }
})

test('create, edit, trash, restore (15, 65)', async ({ page }) => {
  await signUpWithVault(page)
  const title = 'note-' + rnd()
  await createItem(page, 'shell.new.note', title)
  await openItem(page, title)
  await page.getByRole('button', { name: t('item.edit'), exact: true }).click()
  await page.getByLabel(t('editor.title')).fill(title + '-edited')
  await page.getByRole('button', { name: tx('editor.save') }).click()
  await expect(page.getByText(title + '-edited').first()).toBeVisible()
  await openItem(page, title + '-edited')
  await page.getByRole('button', { name: t('item.act.trash') }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: t('item.trash.ok') }).click()
  await expect(page.getByText(t('item.trash.done'))).toBeVisible()
  const side = page.getByRole('navigation', { name: t('shell.nav.label') })
  const more = side.getByRole('button', { name: t('shell.more'), exact: true })
  if ((await more.getAttribute('aria-expanded')) !== 'true') await more.click()
  await side.getByRole('button', { name: t('shell.trash') }).click()
  await openItem(page, title + '-edited')
  await page.getByRole('button', { name: t('itemlist.more') }).first().click()
  await page.getByRole('menuitem', { name: t('itemlist.restore') }).click()
  await page.getByRole('navigation', { name: t('shell.nav.label') }).getByRole('button', { name: t('shell.all') }).click()
  await expect(page.getByText(title + '-edited').first()).toBeVisible()
})

test('edit twice, restore the first version (73)', async ({ page }) => {
  await signUpWithVault(page)
  const title = 'hist-' + rnd()
  await createItem(page, 'shell.new.note', title)
  for (const v of ['v2', 'v3']) {
    await openItem(page, title)
    await page.getByRole('button', { name: t('item.edit'), exact: true }).click()
    await page.getByLabel(t('editor.notes')).fill(v)
    await page.getByRole('button', { name: tx('editor.save') }).click()
    await expect(page.getByRole('button', { name: t('item.edit'), exact: true })).toBeVisible()
  }
  await page.locator('article.item button.more:visible').first().click()
  await page.getByRole('menuitem', { name: t('item.act.history'), exact: true }).click()
  await expect(page.getByText(t('history.current'))).toBeVisible()
  await page.getByRole('button', { name: t('history.restore') }).last().click()
  await page.getByRole('alertdialog').getByRole('button', { name: t('history.restore'), exact: true }).click()
  await expect(page.getByText(t('history.restore.done'))).toBeVisible()
})
