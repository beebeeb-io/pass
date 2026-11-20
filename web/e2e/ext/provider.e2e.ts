// Pass extension as a passkey provider, end to end on the local stack (Chromium only). A Bun RP fixture on :5180 verifies
// every ceremony with @simplewebauthn/server, so the verifier (not our code) accepts or rejects what the extension signs.
import { expect, test, type Page } from '@playwright/test'
import { listCredentials, addVirtualAuthenticator, removeVirtualAuthenticator, type VirtualAuth } from '../lib/webauthn.ts'
import { lockNow, signUpWithVault, type Account } from '../lib/app.ts'
import { t, tx } from '../lib/t.ts'
import { launchExtension, type Launched } from './launch.ts'
import { RP_NAME, startRp, type Rp, type Verdict } from './rp-fixture.ts'

test.skip(({ browserName }) => browserName !== 'chromium', 'extension + CDP virtual authenticator are Chromium only')
test.describe.configure({ mode: 'serial' })

let rp: Rp
let L: Launched
let acct: Account
let vault: Page
let site: Page
let auth: VirtualAuth

const savePrompt = (p: Page) => p.getByText('Save a passkey?', { exact: true })
const choosePrompt = (p: Page) => p.getByText('Sign in with a passkey', { exact: true })
const anyPrompt = (p: Page) => p.getByText(/^(Save a passkey\?|Sign in with a passkey)$/)

/** Clicks a fixture button and returns the verifier's verdict as the page shows it. */
async function verdictAfter(p: Page, button: string, between?: () => Promise<void>): Promise<Verdict> {
  await p.locator('#out').evaluate((e) => { e.textContent = '' })
  await p.locator(button).click()
  await between?.()
  await expect(p.locator('#out')).toContainText('"kind"', { timeout: 30_000 })
  return JSON.parse((await p.locator('#out').textContent())!) as Verdict
}
const userClick = (p: Page, name: string) => p.getByRole('button', { name, exact: true }).click()

test.beforeAll(async ({ browser }) => {
  rp = startRp()
  const ctx = await browser.newContext()
  acct = await signUpWithVault(await ctx.newPage()) // web page, fresh account on the local API
  await ctx.close()
  L = await launchExtension({ headless: false })
  vault = await L.ctx.newPage()
  await vault.goto(L.vaultUrl)
  const welcome = vault.getByRole('button', { name: t('auth.welcome.signin') })
  if (await welcome.isVisible().catch(() => false)) await welcome.click()
  await vault.getByLabel(t('auth.field.email')).fill(acct.email)
  await vault.getByLabel(tx('auth.field.password')).fill(acct.password)
  await vault.getByRole('button', { name: tx('auth.signin.submit') }).click()
  const word1 = vault.getByLabel(t('auth.phrase.word', { n: 1 }), { exact: true })
  if (await word1.waitFor({ timeout: 30_000 }).then(() => true, () => false)) { // a new browser profile has no keys
    for (let i = 0; i < 12; i++) await vault.getByLabel(t('auth.phrase.word', { n: i + 1 }), { exact: true }).fill(acct.phrase[i]!)
    await vault.getByRole('button', { name: t('auth.phrase.submit') }).click()
  }
  await expect(vault.getByRole('region', { name: t('itemlist.title') })).toBeVisible({ timeout: 60_000 })
  site = await L.ctx.newPage()
  await site.goto(rp.origin)
  auth = await addVirtualAuthenticator(site, { hasPrf: false }) // the browser's own passkeys: answers only when Pass steps aside
})
test.afterAll(async () => {
  if (auth) await removeVirtualAuthenticator(auth)
  await L?.close()
  await rp?.close()
})

test('Register: Save a passkey? -> Save -> the verifier accepts, the item is in the vault', async () => {
  await site.bringToFront()
  const v = await verdictAfter(site, '#register', async () => {
    await expect(savePrompt(site)).toBeVisible()
    await expect(site.getByText(RP_NAME)).toHaveCount(0) // the prompt names the site, not the page's own text
    await userClick(site, 'Save passkey')
  })
  expect(v.error).toBeUndefined()
  expect(v.verified).toBe(true)
  expect(v.fmt).toBe('none')
  expect(v.multiDevice).toBe(true) // BE
  expect(v.be).toBe(true) // BS
  expect(v.counter).toBe(0)
  expect(await listCredentials(auth)).toHaveLength(0) // Pass answered, not the browser
  await vault.bringToFront()
  await vault.reload() // the vault tab reads the saved item back from the server
  const list = vault.getByRole('region', { name: t('itemlist.title') })
  const pw = vault.getByLabel(tx('lockscreen.password'))
  await expect(list.or(pw)).toBeVisible({ timeout: 30_000 })
  if (await pw.isVisible()) { // a reload may lock the tab; the item must be there after unlocking too
    await pw.fill(acct.password)
    await vault.getByRole('button', { name: tx('lockscreen.unlock') }).click()
  }
  await expect(list.getByText(RP_NAME).first()).toBeVisible({ timeout: 30_000 })
})

test('Sign in: Sign in with a passkey -> pick -> the verifier accepts the assertion', async () => {
  await site.bringToFront()
  const v = await verdictAfter(site, '#signin', async () => {
    await expect(choosePrompt(site)).toBeVisible()
    await expect(site.getByText(RP_NAME).first()).toBeVisible() // the saved item's title is the option
    await userClick(site, 'Continue')
  })
  expect(v.error).toBeUndefined()
  expect(v.verified).toBe(true)
  expect(v.multiDevice).toBe(true)
  expect(v.counter).toBe(0)
  expect(await listCredentials(auth)).toHaveLength(0)
})

test('Use another way: the browser flow runs and the verifier accepts it', async () => {
  await site.bringToFront()
  const r = await verdictAfter(site, '#register', async () => {
    await expect(savePrompt(site)).toBeVisible()
    await userClick(site, 'Use another way')
  })
  expect(r.error).toBeUndefined()
  expect(r.verified).toBe(true)
  expect(r.multiDevice).toBe(false) // the browser's authenticator, not Pass
  expect(await listCredentials(auth)).toHaveLength(1)

  // two ways to sign in now (the Pass item and the browser's passkey): "Use another way" hands over to the browser
  const v = await verdictAfter(site, '#signin', async () => {
    await expect(choosePrompt(site)).toBeVisible()
    await userClick(site, 'Use another way')
  })
  expect(v.error).toBeUndefined()
  expect(v.verified).toBe(true)
  expect(v.multiDevice).toBe(false)
})

// ---- user verification: the unlock is stale and the site requires UV ----
const verifyPrompt = (p: Page) => p.getByText('Confirm it is you', { exact: true })
/** Moves the worker's clock past the 5 minutes an unlock counts as user-verified (no production hook: Date.now in the worker). */
const ageUnlock = () => L.ctx.serviceWorkers()[0]!.evaluate(() => { const real = Date.now.bind(Date); Date.now = () => real() + 6 * 60_000 })
const verifyWindow = (click: () => Promise<void>) => Promise.all([L.ctx.waitForEvent('page', { predicate: (p) => p.url().includes('/vault.html#verify=') }), click()]).then(([w]) => w)

test('Stale unlock: Verify in Beebeeb Pass opens the extension window; the password is typed there, never in the page', async () => {
  await ageUnlock()
  await site.bringToFront()
  let win!: Page
  const v = await verdictAfter(site, '#signin', async () => {
    await expect(choosePrompt(site)).toBeVisible()
    await userClick(site, 'Continue')
    await expect(verifyPrompt(site)).toBeVisible()
    // nothing to type in the page-injected UI (the shadow root is open in e2e builds, so this looks inside it)
    await expect(site.locator('input, textarea, [contenteditable]')).toHaveCount(0)
    win = await verifyWindow(() => userClick(site, 'Verify in Beebeeb Pass'))
    expect(win.url().startsWith(`${L.vaultUrl}#verify=`)).toBe(true) // the extension's own page, in its own window
    expect(await win.evaluate(() => window.opener === null && window.top === window)).toBe(true)
    await expect(win.getByText('localhost', { exact: true })).toBeVisible() // names the site
    await win.getByLabel('Master password').fill('not the password')
    await win.getByRole('button', { name: 'Verify', exact: true }).click()
    await expect(win.getByRole('alert')).toContainText('wrong')
    await expect(site.locator('#out')).not.toContainText('"kind"') // nothing signed yet
    await win.getByLabel('Master password').fill(acct.password)
    await Promise.all([win.waitForEvent('close'), win.getByRole('button', { name: 'Verify', exact: true }).click()])
  })
  expect(v.error).toBeUndefined()
  expect(v.verified).toBe(true) // the verifier requires the UV flag
  expect(v.multiDevice).toBe(true) // Pass signed it
})

test('Stale unlock: closing the verify window declines, the browser flow runs', async () => {
  await ageUnlock() // the verification above is stale again
  await site.bringToFront()
  const v = await verdictAfter(site, '#signin', async () => {
    await expect(choosePrompt(site)).toBeVisible()
    await userClick(site, 'Continue')
    await expect(verifyPrompt(site)).toBeVisible()
    const win = await verifyWindow(() => userClick(site, 'Verify in Beebeeb Pass'))
    await expect(win.getByLabel('Master password')).toBeEnabled()
    await win.close()
  })
  expect(v.error).toBeUndefined()
  expect(v.verified).toBe(true)
  expect(v.multiDevice).toBe(false) // the browser's authenticator, not Pass
})

test('Pass locked: no prompt, the browser flow runs', async () => {
  await vault.bringToFront()
  await lockNow(vault)
  await site.bringToFront()
  await site.locator('#out').evaluate((e) => { e.textContent = '' })
  await site.locator('#signin').click()
  await expect(site.locator('#out')).toContainText('"kind"', { timeout: 30_000 })
  await expect(anyPrompt(site)).toHaveCount(0)
  const v = JSON.parse((await site.locator('#out').textContent())!) as Verdict
  expect(v.error).toBeUndefined()
  expect(v.verified).toBe(true) // the credential registered in the previous test, signed by the virtual authenticator
  expect(v.multiDevice).toBe(false)
  expect((await listCredentials(auth))[0]!.signCount).toBeGreaterThan(0)
})

test('rpId example.com on localhost: Pass declines, the browser refuses it', async () => {
  const unlock = await vault.getByLabel(tx('lockscreen.password')).isVisible().catch(() => false)
  expect(unlock).toBe(true) // still locked: so a decline here is not "locked"; unlock and ask again
  await vault.getByLabel(tx('lockscreen.password')).fill(acct.password)
  await vault.getByRole('button', { name: tx('lockscreen.unlock') }).click()
  await expect(vault.getByRole('region', { name: t('itemlist.title') })).toBeVisible({ timeout: 60_000 })
  await site.bringToFront()
  const v = await verdictAfter(site, '#signin-other')
  await expect(anyPrompt(site)).toHaveCount(0)
  expect(v.verified).toBe(false)
  expect(v.error).toContain('SecurityError')
})
