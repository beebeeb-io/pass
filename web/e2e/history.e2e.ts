// pm-3: navigation writes browser history; Back goes back inside the app, and a lock is never undone by Back.
import { devices, expect, test, type Page } from '@playwright/test'
import { saveButton, rnd, signUpWithVault, lockScreen } from './lib/app.ts'
import { t } from './lib/t.ts'

const view = (page: Page) => expect(page.locator('.app'))
async function openSettings(page: Page) {
  const gear = page.getByRole('button', { name: t('shell.settings') })
  if (await page.locator('.navtoggle').isVisible()) await page.locator('.navtoggle').click() // the mobile drawer
  await gear.click()
}

for (const [name, use] of [['chromium 1440', { viewport: { width: 1440, height: 900 } }], ['iphone', { ...devices['iPhone 13'] }]] as const) {
  test(`Back stays inside the app (${name})`, async ({ browser }) => {
    const ctx = await browser.newContext(name === 'iphone' ? { ...use, userAgent: undefined, defaultBrowserType: undefined } as never : use)
    const page = await ctx.newPage()
    await signUpWithVault(page)
    const title = 'note-' + rnd()
    await page.getByRole('button', { name: t('shell.newItem') }).first().click()
    await page.getByRole('menuitem', { name: t('shell.new.note') }).click()
    await page.getByLabel(t('editor.title')).fill(title)
    await saveButton(page).click()
    await expect(page.locator('.detail').getByText(title).first()).toBeVisible() // saved: the item shows
    await expect(page.locator('.app')).toHaveAttribute('data-view', 'detail')
    await page.goBack() // the saved item replaced the editor entry: Back is the list
    await expect(page.locator('.app')).toHaveAttribute('data-view', 'list')
    await page.goForward()
    await expect(page.locator('.app')).toHaveAttribute('data-view', 'detail')
    await page.goBack()
    await expect(page.locator('.app')).toHaveAttribute('data-view', 'list')
    await page.locator('.listcol button.il-row').first().click()
    await view(page).toHaveAttribute('data-view', 'detail')
    await page.goBack()
    await view(page).toHaveAttribute('data-view', 'list')

    await openSettings(page)
    const set = page.locator('.set')
    await page.getByRole('navigation', { name: t('settings.nav.label') }).getByRole('button', { name: t('settings.nav.autolock') }).click()
    await expect(set).toHaveAttribute('data-view', 'section')
    await page.goBack()
    await expect(set).toHaveAttribute('data-view', 'list')
    await page.goBack()
    await expect(set).toHaveCount(0)
    await expect(page.getByRole('navigation', { name: t('shell.nav.label') })).toBeAttached()

    await page.locator('.listcol button.il-row').first().click()
    if (await page.locator('.navtoggle').isVisible()) await page.locator('.navtoggle').click()
    await page.getByRole('button', { name: t('shell.account.menu') }).click()
    await page.getByRole('menuitem', { name: t('shell.menu.lock') }).click()
    await expect(lockScreen(page)).toBeVisible()
    await page.goBack()
    await expect(lockScreen(page)).toBeVisible()
    await expect(page.getByText(title)).toHaveCount(0)
    await ctx.close()
  })
}
