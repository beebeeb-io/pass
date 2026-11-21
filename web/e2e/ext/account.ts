// Sign-up helper for the extension specs. Same flow as lib/app.ts signUp (kept local: the shared copy still looks for the old
// code label, `{n}-digit code`, that sign-up renders with the real length). Remove when lib/app.ts is fixed.
import { expect, type Page } from '@playwright/test'
import { createFirstVault, mailCode, PASSWORD, rnd, type Account } from '../lib/app.ts'
import { t, tx } from '../lib/t.ts'

/** Create a fresh account through the six sign-up steps; ends on the "You're in" screen. */
async function signUp(page: Page, opts: { password?: string } = {}): Promise<Account> {
  const email = `e2e-${rnd()}@example.com`
  const password = opts.password ?? PASSWORD
  await page.goto('/')
  await page.getByRole('button', { name: t('auth.welcome.create') }).click()
  await page.getByLabel(t('signup.email.label')).fill(email)
  await page.getByRole('button', { name: t('signup.email.go') }).click()
  await page.getByLabel(/-digit code$/).fill(await mailCode(email))
  await page.getByRole('button', { name: t('signup.verify.go') }).click()
  await page.getByLabel(t('signup.terms.agree')).check()
  await page.getByLabel(t('signup.terms.know')).check()
  await page.getByRole('button', { name: t('signup.continue') }).click()
  await page.getByLabel(tx('signup.pw.label')).fill(password)
  await page.getByLabel(t('signup.pw.confirm')).fill(password)
  await page.getByRole('button', { name: t('signup.continue') }).click()
  await expect(page.getByRole('heading', { name: t('signup.phrase.title') })).toBeVisible()
  const phrase = await page.locator('.su-words .w').allTextContents()
  expect(phrase).toHaveLength(12)
  await page.getByLabel(t('signup.phrase.wrote')).check()
  await page.getByRole('button', { name: t('signup.phrase.go') }).click()
  for (const l of await page.getByLabel(/^Word \d+$/).all()) {
    const n = Number(/Word (\d+)/.exec((await l.evaluate((e) => (e as HTMLInputElement).labels?.[0]?.textContent ?? '')) ?? '')?.[1])
    await l.fill(phrase[n - 1]!)
  }
  await page.getByRole('button', { name: t('signup.confirm.go') }).click()
  await page.getByRole('button', { name: t('signup.device.create') }).click()
  await expect(page.getByRole('heading', { name: t('signup.done.title') })).toBeVisible({ timeout: 60_000 })
  return { email, password, phrase }
}

/** Sign-up, open Pass, create the first vault. Leaves the shell open. */
export async function signUpWithVault(page: Page, name = 'Personal'): Promise<Account> {
  const acct = await signUp(page)
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await createFirstVault(page, name)
  return acct
}
