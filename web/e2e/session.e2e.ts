// Tasks 9, 10, 12, 62: session survives reload and restart; lock screen; PIN; auto-lock; sign-out cleanup; stale key.
import { expect, test } from '@playwright/test'
import { gotoSettings, inShell, lockNow, lockScreen, newUser, signUpWithVault, typePin, unlockWithPassword, PASSWORD, rnd, createItem, openItem, saveButton } from './lib/app.ts'
import { t, tx } from './lib/t.ts'

async function setPin(page: import('@playwright/test').Page, pin: string) {
  await gotoSettings(page, t('settings.nav.autolock'))
  await page.getByRole('button', { name: t('settings.pin.set') }).click()
  await page.getByLabel(t('settings.pin.new')).fill(pin)
  await page.getByLabel(t('settings.pin.again')).fill(pin)
  await page.getByRole('button', { name: t('settings.pin.save') }).click()
  await expect(page.getByText(t('settings.pin.done'))).toBeVisible()
}

test('reload -> lock screen -> password -> vault, no 2FA (10)', async ({ page }) => {
  const a = await signUpWithVault(page)
  await page.reload()
  await expect(lockScreen(page)).toBeVisible()
  await unlockWithPassword(page, a.password)
})

test('browser restart (new context, same storage state) -> lock screen -> password (10)', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const state = await page.context().storageState({ indexedDB: true })
  const ctx = await browser.newContext({ storageState: state })
  const p = await ctx.newPage()
  await p.goto('/')
  await expect(lockScreen(p)).toBeVisible()
  await unlockWithPassword(p, a.password)
  await ctx.close()
})

test('PIN set in settings unlocks after reload (18, 62)', async ({ page }) => {
  await signUpWithVault(page)
  await setPin(page, '482916')
  await page.reload()
  await expect(lockScreen(page)).toBeVisible()
  await typePin(page, '482916')
  await expect(inShell(page)).toBeVisible({ timeout: 60_000 })
})

test('3 wrong PINs remove it and end at sign-in (62)', async ({ page }) => {
  await signUpWithVault(page)
  await setPin(page, '482916')
  await page.reload()
  for (let i = 0; i < 3; i++) {
    await typePin(page, '111222')
    if (i < 2) await expect(page.getByText(t('lockscreen.pinWrong'), { exact: true })).toBeVisible()
  }
  await expect(page.getByText(t('lockscreen.pinGoneTitle'), { exact: true })).toBeVisible()
  // The device keeps its email, so the full sign-in is the password form of the lock screen (no email field).
  await expect(page.getByLabel(tx('lockscreen.password'))).toBeVisible()
  await expect(page.getByRole('button', { name: t('lockscreen.signIn'), exact: true })).toBeVisible()
})

test('lock in tab A locks tab B (10, 12)', async ({ page }) => {
  await signUpWithVault(page)
  const b = await page.context().newPage()
  await b.goto('/')
  await unlockIfLocked(b)
  await lockNow(page)
  await expect(lockScreen(b)).toBeVisible()
})
async function unlockIfLocked(p: import('@playwright/test').Page) {
  if (await lockScreen(p).isVisible().catch(() => false)) await unlockWithPassword(p, PASSWORD)
}

test('auto-lock after 1 minute (clock override)', async ({ page }) => {
  await page.clock.install()
  await signUpWithVault(page)
  await gotoSettings(page, t('settings.nav.autolock'))
  await page.getByLabel(tx('settings.autolock.after'), { exact: true }).click()
  await page.getByRole('menuitem', { name: t('settings.autolock.one') }).click()
  await page.getByRole('button', { name: t('settings.back') }).click()
  await expect(inShell(page)).toBeVisible()
  await page.waitForTimeout(1500) // real time: the shell's own async work (touch re-arms the timer) settles before the fake clock moves
  await page.clock.fastForward(61_000)
  await expect(lockScreen(page)).toBeVisible()
})

test('sign-out leaves only settings in bb-pass', async ({ page }) => {
  await signUpWithVault(page)
  await gotoSettings(page, t('settings.nav.general'))
  await page.getByLabel(tx('settings.theme'), { exact: true }).click()
  await page.getByRole('menuitem', { name: t('settings.theme.dark') }).click()
  await page.getByRole('button', { name: t('settings.back') }).click()
  await page.getByRole('button', { name: t('shell.account.menu') }).click()
  await page.getByRole('menuitem', { name: t('shell.menu.signOut') }).click()
  await page.getByRole('alertdialog').getByRole('button', { name: t('account.security.signout'), exact: true }).click()
  await expect(page.getByLabel(t('auth.field.email')).or(page.getByRole('button', { name: t('auth.welcome.signin') }))).toBeVisible()
  const keys = await page.evaluate(() => new Promise<string[]>((res, rej) => {
    const r = indexedDB.open('bb-pass')
    r.onerror = () => rej(r.error)
    r.onsuccess = () => { const q = r.result.transaction('kv').objectStore('kv').getAllKeys(); q.onsuccess = () => res(q.result.map(String)) }
  }))
  const allowed = ['autoLockMin', 'theme', 'lang', 'clipSecs', 'neverOffer']
  expect(keys.filter((k) => !allowed.includes(k))).toEqual([])
})

test('stale key: password changed elsewhere -> this browser asks to set up the device again', async ({ page, browser }) => {
  const a = await signUpWithVault(page)
  const b = await newUser(browser)
  await b.page.goto('/')
  await b.page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  await b.page.getByRole('button', { name: t('auth.signin.forgot') }).click()
  await b.page.getByRole('button', { name: t('recover.opt.phrase.go') }).click()
  await b.page.getByLabel(t('recover.email')).fill(a.email)
  for (const [i, w] of a.phrase.entries()) await b.page.getByLabel(t('recover.phrase') + ' ' + (i + 1), { exact: true }).fill(w)
  await b.page.getByRole('button', { name: t('recover.phrase.go') }).click()
  const next = PASSWORD + rnd()
  await b.page.getByLabel(tx('recover.pw.label')).fill(next)
  await b.page.getByLabel(t('recover.pw.confirm')).fill(next)
  await b.page.getByRole('button', { name: t('recover.pw.go') }).click()
  await expect(b.page.getByRole('heading', { name: t('recover.done.title') })).toBeVisible({ timeout: 60_000 })
  await page.reload()
  await expect(lockScreen(page).or(page.getByRole('heading', { name: t('lockscreen.endedTitle') }))).toBeVisible()
  if (await lockScreen(page).isVisible()) await page.getByLabel(tx('lockscreen.password')).fill(next), await page.getByRole('button', { name: tx('lockscreen.unlock') }).click()
  await expect(page.getByRole('heading', { name: t('auth.phrase.title') })).toBeVisible({ timeout: 60_000 })
  await b.ctx.close()
})

test('auto-lock fires while a TOTP login is open (the code tick is not activity)', async ({ page }) => {
  await page.clock.install()
  await signUpWithVault(page)
  const title = 'totp-' + rnd()
  await createItem(page, 'shell.new.login', title, [[/username/i, 'ada']])
  await page.getByRole('button', { name: t('item.edit'), exact: true }).click()
  await page.getByLabel(t('editor.totp')).fill('JBSWY3DPEHPK3PXP')
  await saveButton(page).click()
  await openItem(page, title)
  await expect(page.getByText(/^\d{3} ?\d{3}$/).first()).toBeVisible()
  await gotoSettings(page, t('settings.nav.autolock'))
  await page.getByLabel(tx('settings.autolock.after'), { exact: true }).click()
  await page.getByRole('menuitem', { name: t('settings.autolock.one') }).click()
  await page.getByRole('button', { name: t('settings.back') }).click()
  await openItem(page, title)
  await expect(page.getByText(/^\d{3} ?\d{3}$/).first()).toBeVisible()
  await page.waitForTimeout(1500)
  for (let i = 0; i < 7; i++) await page.clock.fastForward(10_000) // the 1 s code tick runs throughout
  await expect(lockScreen(page)).toBeVisible()
})
