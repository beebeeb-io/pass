// Pass passkey-unlock epic, task 11: unlock with a passkey in the extension vault tab (chrome-extension://<id>/vault.html),
// against a CDP virtual authenticator with PRF, plus the popup's "Open Pass" entry on a locked vault. Chromium only.
// The PRF spike was positive on extension pages, so this asserts the offer exists. Product-code reds go to the lead.
import { expect, test } from '@playwright/test'
import { gotoSettings, inShell, lockNow, lockScreen, signUpWithVault } from '../lib/app.ts'
import { t, tx } from '../lib/t.ts'
import { addVirtualAuthenticator, removeVirtualAuthenticator } from '../lib/webauthn.ts'
import { launchExtension } from './launch.ts'

test.skip(({ browserName }) => browserName !== 'chromium', 'CDP virtual authenticator is Chromium only')

test('extension vault tab: turn on passkey unlock, lock, unlock with the passkey; popup offers it when locked', async ({ page }) => {
  test.setTimeout(240_000)
  const acct = await signUpWithVault(page) // fresh account on the web app (lib helpers)
  const L = await launchExtension({ headless: false })
  try {
    const v = await L.ctx.newPage()
    await v.goto(L.vaultUrl)
    expect(new URL(v.url()).protocol).toBe('chrome-extension:')
    const auth = await addVirtualAuthenticator(v, { hasPrf: true })

    // sign in (a new profile has no keys: the 12 words follow)
    const welcome = v.getByRole('button', { name: t('auth.welcome.signin') })
    if (await welcome.isVisible().catch(() => false)) await welcome.click()
    await v.getByLabel(t('auth.field.email')).fill(acct.email)
    await v.getByLabel(tx('auth.field.password')).fill(acct.password)
    await v.getByRole('button', { name: tx('auth.signin.submit') }).click()
    const word1 = v.getByLabel(t('auth.phrase.word', { n: 1 }), { exact: true })
    if (await word1.waitFor({ timeout: 30_000 }).then(() => true, () => false)) {
      for (let i = 0; i < 12; i++) await v.getByLabel(t('auth.phrase.word', { n: i + 1 }), { exact: true }).fill(acct.phrase[i]!)
      await v.getByRole('button', { name: t('auth.phrase.submit') }).click()
    }
    await expect(v.getByRole('region', { name: t('itemlist.title') })).toBeVisible({ timeout: 60_000 })

    // Settings: turn passkey unlock on
    await gotoSettings(v, t('settings.nav.autolock'))
    const sw = v.getByRole('switch', { name: t('settings.passkey') })
    await expect(sw).toBeVisible({ timeout: 30_000 })
    await expect(sw).not.toBeChecked()
    await v.bringToFront() // the extension may open its own install tab; WebAuthn needs the focused document
    await sw.click()
    // the switch flips at once and the toast lasts 1.5 s: the sealed passkey record in storage says the enrolment finished
    await expect.poll(() => v.evaluate(async () => !!(await (globalThis as any).chrome.storage.local.get('passkey')).passkey), { timeout: 60_000 }).toBe(true)
    await expect(sw).toBeChecked()

    // lock, then unlock with the passkey
    await lockNow(v)
    const popup = await L.ctx.newPage()
    await popup.goto(`chrome-extension://${L.extensionId}/popup.html`)
    await expect(popup.getByRole('heading', { name: /^Pass is locked$/ })).toBeVisible({ timeout: 30_000 })
    const open = popup.getByRole('button', { name: 'Open Pass' })
    await expect(open).toBeVisible()
    const opened = L.ctx.waitForEvent('page', { timeout: 15_000 })
    await open.click()
    const tab = await opened
    expect(tab.url()).toBe(L.vaultUrl)
    await tab.close()
    await popup.close()

    await v.bringToFront()
    await v.getByRole('button', { name: t('lockscreen.passkey'), exact: true }).click()
    await expect(inShell(v)).toBeVisible({ timeout: 60_000 })
    await expect(v.getByRole('region', { name: t('itemlist.title') })).toBeVisible()
    await expect(lockScreen(v)).toHaveCount(0)

    await removeVirtualAuthenticator(auth)
  } finally {
    await L.close()
  }
})
