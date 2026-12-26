// master-key-naming-34: an old account (no key binding) signs in with its 12 words on a browser without keys.
// The key-proof start answers 409 key_binding_missing; Pass falls back to POST /v1/auth/verify-recovery-check.
// Needs server master-key-naming/integ 690e15f0 or later and E2E_DB_URL (a psql URL of the LOCAL test database):
// the spec clears users.x25519_public_key for its own throwaway account. Local stack only, never production.
import { execFileSync } from 'node:child_process'
import { expect, test } from '@playwright/test'
import { signIn, signUpWithVault } from './lib/app.ts'
import { t } from './lib/t.ts'

const DB = process.env.E2E_DB_URL
test.skip(!DB, 'E2E_DB_URL (psql URL of the local test database) not set')

test('legacy account without key binding signs in with its 12 words (verify-recovery-check)', async ({ page }) => {
  const a = await signUpWithVault(page)
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.signOut') }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: t('account.security.signout'), exact: true }).click()
  await expect(page.getByLabel(t('auth.field.email')).or(page.getByRole('button', { name: t('auth.welcome.signin') }))).toBeVisible()

  // Make it a legacy account: no key binding stored. The email is ours (e2e-<random>@example.com), never quoted into SQL from outside.
  expect(a.email).toMatch(/^e2e-[a-z0-9]+@example\.com$/)
  const out = execFileSync('psql', [DB!, '-tA', '-c', `UPDATE users SET x25519_public_key = NULL WHERE email = '${a.email}' RETURNING 1`]).toString()
  expect(out).toContain('1')

  const seen: string[] = []
  page.on('response', (r) => {
    const p = new URL(r.url()).pathname
    if (/\/v1\/auth\/(key-proof|verify-recovery-check)/.test(p)) seen.push(`${r.status()} ${p.replace(/^.*\/v1/, '/v1')}`)
  })
  await signIn(page, a, { restore: true }) // types the 12 words; the vault list must open
  expect(seen).toContain('409 /v1/auth/key-proof/start')
  expect(seen.some((s) => /^2\d\d \/v1\/auth\/verify-recovery-check$/.test(s))).toBe(true)
  expect(seen.some((s) => s.endsWith('/key-proof/finish'))).toBe(false)
})
