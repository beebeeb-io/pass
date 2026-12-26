// Tasks 11, 13, 61: sign-up -> first vault -> one item of every type; recovery by phrase; sign-in.
import { expect, test } from '@playwright/test'
import { createItem, inShell, rnd, signIn, signUp, signUpWithVault, PASSWORD, openSignIn } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

test('sign-up ends unlocked with an empty vault prompt (61)', async ({ page }) => {
  await signUp(page)
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await expect(page.getByRole('heading', { name: t('vaults.none.title') })).toBeVisible()
})

test('sign-up -> first vault -> one item of each type (13, 15)', async ({ page }) => {
  await signUpWithVault(page)
  await expect(inShell(page)).toBeVisible()
  const types: [string, RegExp[]][] = [
    ['shell.new.login', [/username/i, /^password/i]], ['shell.new.note', []], ['shell.new.card', []], ['shell.new.identity', []],
    ['shell.new.password', []], ['shell.new.ssh', []], ['shell.new.wifi', []], ['shell.new.api_credential', []],
    ['shell.new.passport', []], ['shell.new.driver_licence', []], ['shell.new.custom', []],
  ]
  for (const [key, labels] of types) {
    await createItem(page, key, `${key.split('.')[2]}-${rnd()}`, labels.map((l) => [l, 'value-' + rnd()] as [RegExp, string]))
  }
})

test('sign out, then sign in again with email and password', async ({ page }) => {
  const a = await signUpWithVault(page)
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.signOut') }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: t('account.security.signout'), exact: true }).click()
  await expect(page.getByLabel(t('auth.field.email')).or(page.getByRole('button', { name: t('auth.welcome.signin') }))).toBeVisible() // the wipe finishes before we reload
  await signIn(page, a, { restore: true })
})

test('wrong password on sign-in shows the error and unlocks nothing', async ({ page }) => {
  const a = await signUpWithVault(page)
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.signOut') }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: t('account.security.signout'), exact: true }).click()
  await expect(page.getByLabel(t('auth.field.email')).or(page.getByRole('button', { name: t('auth.welcome.signin') }))).toBeVisible() // the wipe finishes before we reload
  await page.goto('/')
  await openSignIn(page)
  await page.getByLabel(t('auth.field.email')).fill(a.email)
  await page.getByLabel(tx('auth.field.password')).fill('not the password at all 1!')
  await page.getByRole('button', { name: tx('auth.signin.submit') }).click()
  await expect(page.getByText(t('auth.err.wrong'))).toBeVisible()
})

test('recovery by phrase sets a new password and unlocks (61)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const ctx = await browser.newContext()
  const p = await ctx.newPage()
  await p.goto('/')
  await p.getByRole('button', { name: t('auth.welcome.signin') }).click()
  await p.getByRole('button', { name: t('auth.signin.forgot') }).click()
  await p.getByRole('button', { name: t('recover.opt.phrase.go') }).click()
  await p.getByLabel(t('recover.email')).fill(a.email)
  for (const [i, w] of a.phrase.entries()) await p.getByLabel(t('recover.phrase') + ' ' + (i + 1), { exact: true }).fill(w)
  await p.getByRole('button', { name: t('recover.phrase.go') }).click()
  const next = PASSWORD + rnd()
  await p.getByLabel(tx('recover.pw.label')).fill(next)
  await p.getByLabel(t('recover.pw.confirm')).fill(next)
  await p.getByRole('button', { name: t('recover.pw.go') }).click()
  await expect(p.getByRole('heading', { name: t('recover.done.title') })).toBeVisible({ timeout: 60_000 })
  await p.getByRole('button', { name: t('recover.done.open') }).click()
  await expect(inShell(p)).toBeVisible({ timeout: 60_000 })
  await ctx.close()
})
