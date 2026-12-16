// pass-ext-feel 65: "Sign in with another device" is the whole sign-in. B (signed out, nothing typed) shows a QR + pairing code,
// A (signed in) approves it from Sign in a new device, B lands signed in AND unlocked. No email or password on B.
import { expect, test } from '@playwright/test'
import { inShell, newUser, signUpWithVault } from './lib/app.ts'
import { t } from './lib/t.ts'

const text = async (loc: import('@playwright/test').Locator) => (await loc.first().innerText()).trim()

test('QR sign-in: B signs in from A, no email or password, lands unlocked (65)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  const seen: string[] = []
  b.page.on('request', (r) => seen.push(r.method() + ' ' + new URL(r.url()).pathname))
  await b.page.goto('/')
  await b.page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  // nothing typed: the button is first-class
  await b.page.getByRole('button', { name: t('auth.signin.device') }).click()
  const code = (await text(b.page.locator('[aria-label="' + t('link.code') + '"]'))).replace(/[^A-Z0-9]/gi, '')
  const pairing = await text(b.page.locator('[aria-label="' + t('link.pairing') + '"]'))
  expect(code).toHaveLength(8)
  expect(pairing).toMatch(/^[0-9A-Z]{5}-[0-9A-Z]{5}$/)
  // A: Settings > Sign in a new device (also in Settings > Devices)
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.settings') }).click()
  await page.getByRole('button', { name: t('link.newDevice') }).click()
  await page.getByLabel(t('approve.linkLabel')).fill(pairing)
  await page.getByLabel(t('approve.codeLabel')).fill(code)
  await page.getByRole('button', { name: t('approve.continue') }).click()
  const approve = page.getByRole('button', { name: t('approve.approve') })
  await expect(approve).toBeVisible({ timeout: 60_000 })
  // both screens show the same 6 digits
  const six = (await text(page.locator('.approve-code'))).replace(/\s/g, '')
  expect(six).toMatch(/^\d{6}$/)
  await expect.poll(async () => (await text(b.page.locator('.link-compare b'))).replace(/\s/g, ''), { timeout: 30_000 }).toBe(six)
  await approve.click()
  await expect(page.getByRole('dialog').getByText(t('approve.doneTitle'))).toBeVisible()
  await expect(inShell(b.page)).toBeVisible({ timeout: 60_000 })
  expect(seen.some((s) => /login-start|login-finish|opaque/.test(s))).toBe(false) // no password sign-in call on B
  await b.ctx.close()
})

test('QR sign-in refused: a wrong code, a reused pairing code (65)', async ({ page, browser }) => {
  await signUpWithVault(page)
  const b = await newUser(browser)
  await b.page.goto('/')
  await b.page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  await b.page.getByRole('button', { name: t('auth.signin.device') }).click()
  const code = (await text(b.page.locator('[aria-label="' + t('link.code') + '"]'))).replace(/[^A-Z0-9]/gi, '')
  const pairing = await text(b.page.locator('[aria-label="' + t('link.pairing') + '"]'))
  const open = async () => {
    await page.getByRole('button', { name: t('shell.account.menu') }).click()
    await page.getByRole('menuitem', { name: t('shell.menu.approve') }).click()
    await page.getByLabel(t('approve.linkLabel')).fill(pairing)
  }
  // wrong sign-in code: the exchange fails, B is not signed in, the approver is told
  await open()
  const wrong = code[0] === 'A' ? 'B' + code.slice(1) : 'A' + code.slice(1)
  await page.getByLabel(t('approve.codeLabel')).fill(wrong)
  await page.getByRole('button', { name: t('approve.continue') }).click()
  await expect(page.getByRole('dialog').getByText(t('approve.expiredTitle')).or(page.getByText(t('approve.noMatch')))).toBeVisible({ timeout: 60_000 })
  await expect(inShell(b.page)).toHaveCount(0)
  // the spent pairing code finds nothing now
  await page.keyboard.press('Escape')
  await open()
  await page.getByLabel(t('approve.codeLabel')).fill(code)
  await page.getByRole('button', { name: t('approve.continue') }).click()
  await expect(page.getByText(t('approve.noMatch'))).toBeVisible({ timeout: 30_000 })
  await expect(inShell(b.page)).toHaveCount(0)
  await b.ctx.close()
})
