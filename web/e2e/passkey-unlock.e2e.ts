// Pass passkey-unlock epic, task 09: the "Unlock faster" offer, lock-screen button and settings toggle on the web vault,
// against a CDP virtual authenticator (Chromium only). Product-code reds go to the lead; this spec fixes none.
import { expect, test, type Page } from '@playwright/test'
import { gotoSettings, inShell, lockNow, lockScreen, signUpWithVault, unlockWithPassword } from './lib/app.ts'
import { t } from './lib/t.ts'
import { addVirtualAuthenticator, removeVirtualAuthenticator } from './lib/webauthn.ts'

test.beforeEach(({ browserName }) => { test.skip(browserName !== 'chromium', 'virtual authenticators are Chromium-only') })

const offer = (p: Page) => p.getByRole('region', { name: t('lockscreen.offerPinTitle') })
const passkeyButton = (p: Page) => p.getByRole('button', { name: t('lockscreen.passkey'), exact: true })

/** Reload (which locks), unlock with the password: the once-per-page-load offer appears over the vault list. */
async function reloadToOffer(page: Page, password: string) {
  await page.reload()
  await expect(lockScreen(page)).toBeVisible()
  await unlockWithPassword(page, password)
  await expect(offer(page)).toBeVisible()
}

async function acceptOffer(page: Page, password: string) {
  await reloadToOffer(page, password)
  await offer(page).getByRole('button', { name: t('lockscreen.offerPasskey') }).click()
  await expect(offer(page)).toBeHidden()
}

test('PRF authenticator: offer, lock, unlock, reload, unlock, turn off', async ({ page }) => {
  const auth = await addVirtualAuthenticator(page, { hasPrf: true })
  try {
    const a = await signUpWithVault(page)
    await acceptOffer(page, a.password)

    await lockNow(page)
    await passkeyButton(page).click()
    await expect(inShell(page)).toBeVisible({ timeout: 60_000 })
    await expect(page.getByRole('region', { name: t('itemlist.title') })).toBeVisible()

    await page.reload()
    await expect(lockScreen(page)).toBeVisible()
    await passkeyButton(page).click()
    await expect(inShell(page)).toBeVisible({ timeout: 60_000 })

    await gotoSettings(page, t('settings.nav.autolock'))
    const sw = page.getByRole('switch', { name: t('settings.passkey') })
    await expect(sw).toBeChecked()
    await sw.click()
    await expect(sw).not.toBeChecked()
    await expect(page.getByText(t('settings.saved')).first()).toBeVisible()

    await lockNow(page)
    await expect(passkeyButton(page)).toHaveCount(0)
    await unlockWithPassword(page, a.password)
  } finally { await removeVirtualAuthenticator(auth) }
})

test('no-PRF authenticator: the offer ends in the fallback, nothing stored, password works', async ({ page }) => {
  const auth = await addVirtualAuthenticator(page, { hasPrf: false })
  try {
    const a = await signUpWithVault(page)
    await reloadToOffer(page, a.password)
    await offer(page).getByRole('button', { name: t('lockscreen.offerPasskey') }).click()
    await expect(offer(page).getByText(t('lockscreen.offerNoPrfBody'))).toBeVisible()
    await expect(offer(page).getByRole('button', { name: t('lockscreen.offerPasskey') })).toHaveCount(0)
    await expect(offer(page).getByRole('button', { name: t('lockscreen.offerSetPin') })).toBeVisible()

    await lockNow(page)
    await expect(passkeyButton(page)).toHaveCount(0)
    await unlockWithPassword(page, a.password)

    await gotoSettings(page, t('settings.nav.autolock'))
    const sw = page.getByRole('switch', { name: t('settings.passkey') })
    await expect(sw).toBeVisible()
    await expect(sw).not.toBeChecked()
  } finally { await removeVirtualAuthenticator(auth) }
})

test('cancelled passkey prompt: still locked, no error banner', async ({ page }) => {
  const auth = await addVirtualAuthenticator(page, { hasPrf: true })
  try {
    const a = await signUpWithVault(page)
    await acceptOffer(page, a.password)
    await lockNow(page)

    await removeVirtualAuthenticator(auth) // nothing can answer: the browser reports NotAllowedError
    await passkeyButton(page).click()
    await page.waitForTimeout(3000)
    await expect(lockScreen(page)).toBeVisible()
    await expect(page.getByText(t('lockscreen.passkeyFailed'))).toHaveCount(0)
    await expect(page.getByRole('alert')).toHaveCount(0)
    await expect(inShell(page)).toHaveCount(0)
  } finally { await removeVirtualAuthenticator(auth) }
})
