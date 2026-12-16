// pass-ext-feel 65: the extension (new, signed out) signs in from a QR approved on the web vault; nothing typed on the extension.
// Chromium only (the extension is loaded into a persistent context). Local stack only.
import { expect, test } from '@playwright/test'
import { inShell, signUpWithVault } from '../lib/app.ts'
import { t } from '../lib/t.ts'
import { launchExtension } from './launch.ts'

test.skip(({ browserName }) => browserName !== 'chromium', 'loads the Chromium build of the extension')

const text = async (loc: import('@playwright/test').Locator) => (await loc.first().innerText()).trim()

for (const surface of ['vault', 'popup'] as const) {
  test(`extension ${surface}: QR sign-in from the web vault lands unlocked, no password (65)`, async ({ page }) => {
    test.setTimeout(240_000)
    await signUpWithVault(page)
    const L = await launchExtension({ headless: true })
    try {
      const v = await L.ctx.newPage()
      await v.goto(surface === 'vault' ? L.vaultUrl : `chrome-extension://${L.extensionId}/popup.html`)
      const calls: string[] = []
      v.on('request', (r) => calls.push(new URL(r.url()).pathname))
      await v.getByRole('button', { name: t('auth.welcome.signin') }).click().catch(() => undefined) // vault: welcome first; popup: straight to the form
      await v.getByRole('button', { name: t('auth.signin.device') }).click()
      const code = (await text(v.locator('[aria-label="' + t('link.code') + '"]'))).replace(/[^A-Z0-9]/gi, '')
      const pairing = await text(v.locator('[aria-label="' + t('link.pairing') + '"]'))
      await page.getByRole('button', { name: t('shell.account.menu') }).click()
      await page.getByRole('menuitem', { name: t('shell.settings') }).click()
      await page.getByRole('button', { name: t('link.newDevice') }).click()
      await page.getByLabel(t('approve.linkLabel')).fill(pairing)
      await page.getByLabel(t('approve.codeLabel')).fill(code)
      await page.getByRole('button', { name: t('approve.continue') }).click()
      const approve = page.getByRole('button', { name: t('approve.approve') })
      await expect(approve).toBeVisible({ timeout: 60_000 })
      await approve.click()
      await expect(page.getByRole('dialog').getByText(t('approve.doneTitle'))).toBeVisible()
      await expect(surface === 'vault' ? inShell(v) : v.getByRole('region', { name: t('itemlist.title') }).or(inShell(v))).toBeVisible({ timeout: 60_000 })
      expect(calls.some((p) => /opaque|login-start|login-finish/.test(p))).toBe(false)
    } finally { await L.close() }
  })
}
