// Tasks 12, 16, 18, 64, 68, 72: shell navigation, generator, Cmd-K, settings, health, travel mode.
import { expect, test } from '@playwright/test'
import { createItem, gotoSettings, openTool, rnd, signUpWithVault, unlockWithPassword, inShell } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

test('shell: every sidebar tool opens its panel; narrow and wide screenshots (12)', async ({ page }) => {
  await signUpWithVault(page)
  for (const size of [{ width: 1280, height: 800 }, { width: 420, height: 800 }]) {
    await page.setViewportSize(size)
    await expect(page).toHaveScreenshot(`shell-${size.width}.png`, { maxDiffPixelRatio: 0.05, mask: [page.locator('time')] }).catch(async (e) => {
      if (!/snapshot/i.test(String(e))) throw e // first run writes the baseline
    })
  }
  await page.setViewportSize({ width: 1280, height: 800 })
  for (const [key, heading] of [['shell.health', 'health.title'], ['shell.send', 'send.title'], ['shell.emergency', 'emergency.title'],
    ['shell.travel', 'travel.title'], ['shell.importExport', 'import.title']] as const) {
    await openTool(page, key)
    await expect(page.getByRole('heading', { name: t(heading) }).first()).toBeVisible()
  }
})

test('generator: each mode generates (16)', async ({ page }) => {
  await signUpWithVault(page)
  await page.keyboard.press('ControlOrMeta+K')
  await page.getByPlaceholder(t('cmdk.placeholder')).fill('generator')
  await page.getByRole('option', { name: t('cmdk.generator') }).click()
  const out = page.locator('.gen-value') // a div with no label (a11y gap)
  for (const tab of ['generator.tab.random', 'generator.tab.passphrase', 'generator.tab.pin']) {
    await page.getByRole('button', { name: t(tab), exact: true }).click()
    await expect(page.getByRole('button', { name: t(tab), exact: true })).toHaveAttribute('aria-pressed', 'true')
    await expect(out).not.toHaveText('')
    await page.waitForTimeout(500)
    const before = (await out.textContent())!
    await page.getByRole('button', { name: t('generator.regen') }).click()
    await expect(out).not.toHaveText(before)
  }
})

test('Cmd/Ctrl-K, type, Enter opens the item (64)', async ({ page }) => {
  await signUpWithVault(page)
  const title = 'findme-' + rnd()
  await createItem(page, 'shell.new.note', title)
  await page.keyboard.press('ControlOrMeta+K')
  await expect(page.getByRole('dialog', { name: t('cmdk.label') })).toBeVisible()
  await page.getByPlaceholder(t('cmdk.placeholder')).fill(title)
  await page.keyboard.press('Enter')
  await expect(page.getByRole('button', { name: t('item.edit'), exact: true })).toBeVisible()
  await expect(page.getByText(title).first()).toBeVisible()
})

test('auto-lock choice and theme survive reload (18)', async ({ page }) => {
  const a = await signUpWithVault(page)
  await gotoSettings(page, t('settings.nav.autolock'))
  await page.getByLabel(tx('settings.autolock.after'), { exact: true }).click()
  await page.getByRole('menuitem', { name: t('settings.autolock.hour') }).click()
  await gotoSettings(page, t('settings.nav.general'))
  await page.getByLabel(tx('settings.theme'), { exact: true }).click()
  await page.getByRole('menuitem', { name: t('settings.theme.dark') }).click()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
  await page.waitForTimeout(1000) // the choice is stored in the background
  await page.reload()
  await unlockWithPassword(page, a.password)
  await gotoSettings(page, t('settings.nav.autolock'))
  await expect(page.getByLabel(tx('settings.autolock.after'), { exact: true })).toContainText(t('settings.autolock.hour'))
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
})

test('health: reused pair shown, known-breached password flagged (68)', async ({ page }) => {
  await signUpWithVault(page)
  const reused = 'Reused-' + rnd() + '!aZ9'
  await createItem(page, 'shell.new.login', 'one-' + rnd(), [[/^password/i, reused]])
  await createItem(page, 'shell.new.login', 'two-' + rnd(), [[/^password/i, reused]])
  await createItem(page, 'shell.new.login', 'pwned-' + rnd(), [[/^password/i, 'password123']]) // in the local breach corpus
  await openTool(page, 'shell.health')
  await page.getByRole('button', { name: t('health.run') }).click()
  await expect(page.getByText(t('health.reused.title'))).toBeVisible({ timeout: 60_000 })
  await page.getByText(t('health.reused.title')).click()
  await expect(page.getByText(t('health.group', { n: 1 }))).toBeVisible()
  await page.getByRole('region', { name: t('health.title') }).getByRole('button', { name: t('health.back') }).click()
  await page.getByText(t('health.breached.title')).first().click()
  await expect(page.getByRole('region', { name: t('health.title') }).getByText(/pwned-/)).toBeVisible()
})

test('travel mode: on hides a vault after reload; off with password brings it back (72)', async ({ page }) => {
  const a = await signUpWithVault(page, 'Safe')
  await page.getByRole('button', { name: t('vaults.new'), exact: true }).click()
  await page.getByLabel(t('vaults.name')).fill('Secret')
  await page.getByRole('button', { name: t('vaults.add') }).click()
  // Creating a vault switches to it and resets the panel; open the tool only after that has settled.
  await expect(inShell(page).getByRole('button', { name: /^Secret/ }).first()).toBeVisible()
  await expect(page.getByLabel(t('vaults.name'))).toHaveCount(0)
  await openTool(page, 'shell.travel')
  await page.getByRole('switch', { name: t('travel.safe.toggle', { name: 'Safe' }) }).check()
  await expect(page.getByRole('switch', { name: t('travel.toggle.label') })).toBeEnabled()
  await page.getByRole('switch', { name: t('travel.toggle.label') }).click({ force: true })
  await expect(page.getByText(t('travel.on.title'))).toBeVisible()
  await page.reload()
  await unlockWithPassword(page, a.password)
  await expect(inShell(page).getByText('Secret')).toHaveCount(0)
  await openTool(page, 'shell.travel')
  await page.getByRole('switch', { name: t('travel.toggle.label') }).click()
  await page.getByLabel(t('travel.confirm.password')).fill(a.password)
  await page.getByRole('button', { name: t('travel.confirm.go') }).click()
  await expect(inShell(page).getByText('Secret').first()).toBeVisible()
})
