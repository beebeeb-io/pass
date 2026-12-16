// pass-ext-feel 65: the extension (new, signed out) signs in from a QR approved on the web vault; nothing typed on the extension.
// Chromium only (the extension is loaded into a persistent context). Local stack only.
import { expect, test } from '@playwright/test'
import { inShell, signUpWithVault } from '../lib/app.ts'
import { t } from '../lib/t.ts'
import { launchExtension } from './launch.ts'

test.skip(({ browserName }) => browserName !== 'chromium', 'loads the Chromium build of the extension')

const text = async (loc: import('@playwright/test').Locator) => (await loc.first().innerText()).trim()

for (const surface of ['vault', 'popup', 'wizard'] as const) {
  test(`extension ${surface}: QR sign-in from the web vault lands unlocked, no password (65)`, async ({ page }) => {
    test.setTimeout(240_000)
    await signUpWithVault(page)
    const L = await launchExtension({ headless: true })
    try {
      let v = await L.ctx.newPage()
      await v.goto(surface === 'vault' ? L.vaultUrl : surface === 'wizard' ? L.vaultUrl + '#welcome-account' : `chrome-extension://${L.extensionId}/popup.html`)
      if (surface === 'vault') await v.getByRole('button', { name: t('auth.welcome.signin') }).click()
      if (surface === 'popup') {
        // the popup opens the QR in a vault tab (a popup closes when it loses focus)
        const tab = L.ctx.waitForEvent('page', { predicate: (p) => p.url().includes('#signin-device') })
        await v.getByRole('button', { name: 'Sign in with another device' }).click()
        v = await tab
      } else await v.getByRole('button', { name: surface === 'wizard' ? 'Sign in with another device' : t('auth.signin.device') }).click()
      const calls: string[] = []
      v.on('request', (r) => calls.push(new URL(r.url()).pathname))
      const code = (await text(v.locator('[aria-label="' + t('link.code') + '"]'))).replace(/[^A-Z0-9]/gi, '')
      const pairing = await text(v.locator('[aria-label="' + t('link.pairing') + '"]'))
      const cap = async (n: string) => { if (process.env.CAP_DIR) await v.screenshot({ path: `${process.env.CAP_DIR}/${surface}-${n}.png` }) }
      await cap('1-qr')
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
      // vault: the app; popup tab: reloads into the app; wizard: moves on to step 3
      await expect(inShell(v).or(v.getByRole('heading', { name: /desktop|Beebeeb Pass for/i })).or(v.locator('.wz-step, .wz-cl h1').first())).toBeVisible({ timeout: 60_000 })
      await cap('2-signed-in')
      expect(calls.some((p) => /opaque|login-start|login-finish/.test(p))).toBe(false)
    } finally { await L.close() }
  })
}
