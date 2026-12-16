// pf-206/pf-207 proofs: device-link cancel returns to the start and leaves no half state; recovery and device link both leave a
// sealed session (a reload asks to unlock, IndexedDB bb-pass/kv has `session`), not the plain sign-in form.
import { expect, test, type Page } from '@playwright/test'
import { inShell, lockNow, lockScreen, newUser, PASSWORD, rnd, signUpWithVault, unlockWithPassword } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

const kvKeys = (page: Page) => page.evaluate(() => new Promise<string[]>((res, rej) => {
  const r = indexedDB.open('bb-pass')
  r.onerror = () => rej(r.error)
  r.onsuccess = () => { const q = r.result.transaction('kv').objectStore('kv').getAllKeys(); q.onsuccess = () => res(q.result.map(String)) }
}))

async function startLink(page: Page, a: { email: string; password: string }): Promise<string> {
  await page.goto('/')
  await page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  await page.getByLabel(t('auth.field.email')).fill(a.email)
  await page.getByLabel(tx('auth.field.password')).fill(a.password)
  await page.getByRole('button', { name: t('auth.signin.submit'), exact: true }).click()
  await page.getByRole('button', { name: t('auth.phrase.approve') }).click()
  const code = (await page.getByLabel(t('link.code')).or(page.locator('[aria-label="' + t('link.code') + '"]')).first().innerText()).replace(/[^A-Z0-9]/gi, '')
  expect(code).toHaveLength(8)
  return code
}

async function approve(page: Page, code: string) {
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.approve') }).click()
  await page.getByLabel(t('approve.codeLabel')).fill(code)
  await page.getByRole('button', { name: t('approve.continue') }).click()
  await page.getByRole('button', { name: t('approve.approve') }).click()
  await expect(page.getByRole('dialog').getByText(t('approve.doneTitle'))).toBeVisible() // the card is a dialog now, its title is not a heading
}

test('device link: cancel returns to the start, a new start gets a fresh code (206)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  const first = await startLink(b.page, a)
  await b.page.getByRole('button', { name: t('link.back') }).click()
  // back lands on where the link started: this browser has no keys yet ("Set up this device")
  await expect(b.page.getByRole('heading', { name: t('auth.phrase.title') })).toBeVisible()
  await expect(b.page.getByLabel(t('link.code'))).toHaveCount(0)
  // a second start is a new request, not the cancelled one
  await b.page.getByRole('button', { name: t('auth.phrase.approve') }).click()
  const second = (await b.page.getByLabel(t('link.code')).or(b.page.locator('[aria-label="' + t('link.code') + '"]')).first().innerText()).replace(/[^A-Z0-9]/gi, '')
  expect(second).toHaveLength(8)
  expect(second).not.toBe(first)
  // "Use email and password instead" also leaves the link
  await b.page.getByRole('button', { name: t('link.useEmail') }).click()
  await expect(b.page.getByRole('heading', { name: t('auth.phrase.title') })).toBeVisible()
  await expect(b.page.getByLabel(t('link.code'))).toHaveCount(0)
  await b.ctx.close()
})

test('device link: an approval started before lock is gone after lock and unlock, B is not approved (206)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  const code = await startLink(b.page, a)
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.approve') }).click()
  await page.getByLabel(t('approve.codeLabel')).fill(code)
  await page.getByRole('button', { name: t('approve.continue') }).click()
  const approveBtn = page.getByRole('button', { name: t('approve.approve') })
  await expect(approveBtn).toBeVisible()
  // lock and unlock A while the review screen is open: the in-memory approver state is cleared by lock
  await page.keyboard.press('Control+Shift+L') // the review card is a modal dialog over the account menu: lock with the shortcut
  await expect(lockScreen(page)).toBeVisible()
  await unlockWithPassword(page, a.password)
  // the review screen (and its in-memory approver state) is gone after lock+unlock: no Approve button, nothing was sent to B
  await expect(approveBtn).toHaveCount(0)
  await expect(page.getByText(t('approve.reviewSub'))).toHaveCount(0)
  // B was never approved
  await expect(b.page.getByRole('heading', { name: t('link.approvedTitle') })).toHaveCount(0)
  await b.ctx.close()
})

test('device link finish seals the session: reload asks to unlock (207)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  const code = await startLink(b.page, a)
  await approve(page, code)
  await expect(b.page.getByRole('heading', { name: t('link.approvedTitle') })).toBeVisible({ timeout: 60_000 })
  await b.page.getByLabel(tx('link.password')).fill(a.password)
  await b.page.getByRole('button', { name: t('link.open') }).click()
  await expect(inShell(b.page)).toBeVisible({ timeout: 60_000 })
  await b.page.reload()
  await expect(lockScreen(b.page)).toBeVisible({ timeout: 30_000 })
  expect(await kvKeys(b.page)).toContain('session')
  await b.ctx.close()
})

test('recovery by phrase on a fresh context: reload shows "Pass is locked" and the session is stored (207)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  const p = b.page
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
  await p.reload()
  await expect(lockScreen(p)).toBeVisible({ timeout: 30_000 })
  expect(await kvKeys(p)).toContain('session')
  await unlockWithPassword(p, next)
  await b.ctx.close()
})
