// pf-209 proof: an encrypted Pass export of one item per type re-imports with the same total, the preview total equals the result,
// and every type shows up in the preview counts.
import { expect, test } from '@playwright/test'
import { createItem, gotoSettings, openTool, rnd, signUpWithVault } from './lib/app.ts'
import { t } from './lib/t.ts'
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

const TYPES = ['login', 'note', 'card', 'identity', 'password', 'ssh', 'wifi', 'api_credential', 'passport', 'driver_licence', 'custom']

test('export then import round trip keeps the count of every type (209)', async ({ page }) => {
  const a = await signUpWithVault(page)
  for (const ty of TYPES) await createItem(page, `shell.new.${ty}`, `${ty}-${rnd()}`)
  await gotoSettings(page, t('settings.nav.data'))
  await page.getByRole('button', { name: t('settings.data.export') }).filter({ hasText: t('settings.data.export.sub') }).click()
  await page.getByRole('button', { name: t('export.format.enc') }).click()
  const filePw = (await page.getByLabel(t('export.filepw'), { exact: true }).inputValue()).trim()
  await page.getByLabel(t('export.account')).fill(a.password)
  const dl = page.waitForEvent('download')
  await page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click()
  const file = join(test.info().outputDir, 'export.zip')
  mkdirSync(test.info().outputDir, { recursive: true })
  await (await dl).saveAs(file)
  await expect(page.getByText(/Exported 1 vault/)).toBeVisible()

  await openTool(page, 'shell.importExport')
  await page.getByLabel(t('import.source.search')).fill('Beebeeb')
  await page.locator('.imp-src').filter({ hasText: /Beebeeb Pass/ }).first().click()
  await page.getByLabel(t('import.file.label')).setInputFiles(file)
  await page.getByLabel(t('import.password.label')).fill(filePw)
  await page.getByRole('button', { name: t('import.password.open') }).click()
  await expect(page.getByRole('heading', { name: t('import.preview.title') })).toBeVisible({ timeout: 60_000 })
  const n = TYPES.length
  await expect(page.getByText(t('import.preview.ready', { n }))).toBeVisible()
  await expect(page.getByText(t('import.preview.caption', { n, skip: 0 }), { exact: false })).toBeVisible()
  // none skipped; the per-type line names a count for each type (11 types, 1 each: "1 login, 1 card, ...")
  await expect(page.getByText(/skipped$/)).toHaveCount(0)
  const counts = (await page.locator('.imp-row small').first().innerText()).toLowerCase()
  for (const ty of TYPES) expect(counts, ty).toContain(`1 ${t(`import.count.${ty}.one`).toLowerCase()}`)
  expect(counts.split(',')).toHaveLength(n)
  await page.getByRole('button', { name: new RegExp(`^Import ${n} items`) }).click()
  // It goes back into the vault it came from: every item is found there, none comes in a second time.
  await expect(page.getByText(t('import.result.updated', { n })).or(page.getByText(t('import.result.here', { n })))).toBeVisible({ timeout: 60_000 })
})
