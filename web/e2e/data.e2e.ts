// Tasks 17, 66, 74: import every fixture, export + re-import, 6 MiB attachment round trip.
import { expect, test, type Page } from '@playwright/test'
import { createItem, gotoSettings, openItem, openTool, rnd, signUpWithVault } from './lib/app.ts'
import { t, tx } from './lib/t.ts'
import { createHash } from 'node:crypto'
import { readdirSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'

const FIX = join(import.meta.dirname, '../../crates/beebeeb-pass-import/tests/fixtures')
// fixture file -> text typed in "Search sources". README files and the password-protected / encrypted ones are skipped.
const SOURCE: Record<string, string> = {
  '1password.csv': '1Password', 'bitwarden.csv': 'Bitwarden', 'bitwarden.json': 'Bitwarden', 'chrome.csv': 'Chrome', 'edge.csv': 'Edge',
  'firefox.csv': 'Firefox', 'keepass.csv': 'KeePass', 'keepassxc.csv': 'KeePass', 'keepass.xml': 'KeePass', 'keeper.csv': 'Keeper',
  'keeper.json': 'Keeper', 'lastpass.csv': 'LastPass', 'nordpass.csv': 'NordPass', 'proton.csv': 'Proton', 'proton.json': 'Proton',
  'safari.csv': 'Safari', 'dashlane.json': 'Dashlane',
}
// beebeeb-pass.json is the raw content of our encrypted file (the app asks for a password); the export test covers that path.
const files = readdirSync(FIX).filter((f) => f in SOURCE)

async function importFile(page: Page, source: string, path: string) {
  await openTool(page, 'shell.importExport')
  await page.getByRole('button', { name: t('settings.data.import') }).first().click().catch(() => {})
  await page.getByLabel(t('import.source.search')).fill(source)
  // The source rows are <button role=listitem> (no accessible name), so match them by class and text.
  const rows = page.locator('.imp-src').filter({ hasText: new RegExp(source, 'i') })
  const ext = path.split('.').pop()!
  const exact = rows.filter({ hasText: `(${ext})` })
  await ((await exact.count()) ? exact : rows).first().click()
  await page.getByLabel(t('import.file.label')).setInputFiles(path)
  await expect(page.getByRole('heading', { name: t('import.preview.title') })).toBeVisible({ timeout: 60_000 })
  await page.getByRole('button', { name: /^Import \d+ items? into/ }).click()
  await expect(page.getByRole('heading', { name: /Import finished|Imported with some items left out/ })).toBeVisible({ timeout: 60_000 })
}

test.describe('import fixtures (17)', () => {
  for (const f of files) {
    test(`${f} previews and imports`, async ({ page }) => {
      await signUpWithVault(page)
      await importFile(page, SOURCE[f]!, join(FIX, f))
    })
  }
})

test('encrypted export re-imports with the same item count; CSV needs the password (66)', async ({ page }) => {
  const a = await signUpWithVault(page)
  for (let i = 0; i < 3; i++) await createItem(page, 'shell.new.login', `exp-${i}-${rnd()}`, [[/^password/i, 'pw-' + rnd()]])
  await gotoSettings(page, t('settings.nav.data'))
  await page.getByRole('button', { name: t('settings.data.export') }).filter({ hasText: t('settings.data.export.sub') }).click()
  await page.getByRole('button', { name: t('export.format.enc') }).click()
  // The file password defaults to a generated passphrase.
  const FILE_PW = (await page.getByLabel(t('export.filepw'), { exact: true }).inputValue()).trim()
  expect(FILE_PW.split('-')).toHaveLength(5)
  await page.getByLabel(t('export.account')).fill(a.password)
  const dl = page.waitForEvent('download')
  await page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click()
  const file = join(test.info().outputDir, 'export.zip')
  mkdirSync(test.info().outputDir, { recursive: true })
  await (await dl).saveAs(file)
  await expect(page.getByText(/Exported 1 vault/)).toBeVisible()
  // CSV: no download without the account password
  await page.getByRole('button', { name: t('export.format.csv') }).click()
  await page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click()
  await expect(page.getByLabel(t('export.account'))).toBeVisible()
  await page.getByLabel(t('export.account')).fill(a.password)
  const csv = page.waitForEvent('download')
  await page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click()
  expect((await csv).suggestedFilename()).toBe(t('export.file.csv'))
  // re-import the encrypted file
  await openTool(page, 'shell.importExport')
  await page.getByLabel(t('import.source.search')).fill('Beebeeb')
  await page.locator('.imp-src').filter({ hasText: /Beebeeb Pass/ }).first().click()
  await page.getByLabel(t('import.file.label')).setInputFiles(file)
  await page.getByLabel(t('import.password.label')).fill(FILE_PW)
  await page.getByRole('button', { name: t('import.password.open') }).click()
  await expect(page.getByRole('button', { name: /^Import 3 items into/ })).toBeVisible({ timeout: 60_000 })
})

test('attachment: 6 MiB upload (2 chunks), download equals original; delete removes it (74)', async ({ page }) => {
  await signUpWithVault(page)
  const title = 'att-' + rnd()
  await createItem(page, 'shell.new.document', title)
  await openItem(page, title)
  const bytes = Buffer.alloc(6 * 1024 * 1024)
  for (let i = 0; i < bytes.length; i += 4) bytes.writeUInt32LE((i * 2654435761) >>> 0, i)
  const path = join(test.info().outputDir, 'six.bin')
  mkdirSync(test.info().outputDir, { recursive: true })
  writeFileSync(path, bytes)
  await page.locator('input[type=file]').setInputFiles(path)
  await expect(page.getByText(t('attachments.added'))).toBeVisible({ timeout: 120_000 })
  const dl = page.waitForEvent('download')
  await page.getByRole('button', { name: t('attachments.downloadFile', { name: 'six.bin' }) }).click()
  const saved = join(test.info().outputDir, 'back.bin')
  await (await dl).saveAs(saved)
  const sha = (b: Buffer) => createHash('sha256').update(b).digest('hex')
  expect(sha(readFileSync(saved))).toBe(sha(bytes))
  await page.getByRole('button', { name: t('attachments.more', { name: 'six.bin' }) }).click()
  await page.getByRole('menuitem', { name: tx('attachments.delete') }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: tx('attachments.delete') }).click()
  await expect(page.getByText(t('attachments.deleted'))).toBeVisible()
})

test('export file password: a weak typed one is refused, a generated one works (127)', async ({ page }) => {
  const a = await signUpWithVault(page)
  await createItem(page, 'shell.new.login', `exp-${rnd()}`, [[/^password/i, 'pw-' + rnd()]])
  await gotoSettings(page, t('settings.nav.data'))
  await page.getByRole('button', { name: t('settings.data.export') }).filter({ hasText: t('settings.data.export.sub') }).click()
  await page.getByRole('button', { name: t('export.format.enc') }).click()
  await page.getByLabel(t('export.account')).fill(a.password)
  // Typed and weak: refused, nothing downloaded.
  await page.getByRole('button', { name: t('export.gen.own') }).click()
  await page.getByLabel(tx('export.filepw')).fill('password1')
  await page.getByLabel(t('export.account')).fill(a.password)
  let downloaded = false
  page.on('download', () => { downloaded = true })
  await page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click()
  await expect(page.getByText(t('export.err.weak'))).toBeVisible({ timeout: 60_000 })
  expect(downloaded).toBe(false)
  // Back to the generated passphrase: works.
  await page.getByRole('button', { name: t('export.gen.use') }).click()
  await expect(page.getByLabel(t('export.filepw'), { exact: true })).toHaveValue(/\w+-\w+-\w+-\w+-\w+/)
  await page.getByLabel(t('export.account')).fill(a.password)
  const dl = page.waitForEvent('download')
  await page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click()
  expect((await dl).suggestedFilename()).toBe(t('export.file.enc'))
})
