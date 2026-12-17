import { expect, type Browser, type BrowserContext, type Page, type Request } from '@playwright/test'
import { t, tx } from './t.ts'
import { TYPE_LABEL } from '../../../ui/src/list.ts'
import type { ItemType } from '../../../ui/src/pass/types.ts'

export const MAILPIT = process.env.E2E_MAILPIT_URL ?? 'http://localhost:8025'
export const PASSWORD = 'correct horse battery staple 42!'
export const rnd = () => Math.random().toString(36).slice(2, 10)

export type Account = { email: string; password: string; phrase: string[] }

/** The 6+ digit code the local API mailed to `email` (Mailpit REST API). */
export async function mailCode(email: string): Promise<string> {
  for (let i = 0; i < 40; i++) {
    const q = await fetch(`${MAILPIT}/api/v1/search?query=${encodeURIComponent('to:' + email)}`)
    const { messages } = (await q.json()) as { messages: { ID: string }[] }
    if (messages.length) {
      const m = (await (await fetch(`${MAILPIT}/api/v1/message/${messages[0]!.ID}`)).json()) as { Text: string }
      const code = /\b(\d{6,8})\b/.exec(m.Text)?.[1]
      if (code) return code
    }
    await new Promise((r) => setTimeout(r, 500))
  }
  throw new Error(`no mail for ${email}`)
}

/** Create a fresh account through the six sign-up steps (master key first, then the password); ends on the "You're in" screen. */
export async function signUp(page: Page, opts: { password?: string; email?: string } = {}): Promise<Account> {
  const email = opts.email ?? `e2e-${rnd()}@example.com`
  const password = opts.password ?? PASSWORD
  await page.goto('/')
  await page.getByRole('button', { name: t('auth.welcome.create') }).click()
  await page.getByLabel(t('signup.email.label')).fill(email)
  await page.getByRole('button', { name: t('signup.email.go') }).click()
  await page.getByLabel(/-digit code$/).fill(await mailCode(email))
  const go = page.getByRole('button', { name: t('signup.verify.go') })
  if (await go.isVisible().catch(() => false)) await go.click() // the code step may submit on its own
  await page.getByLabel(t('signup.terms.agree')).check()
  await page.getByLabel(t('signup.terms.know')).check()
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
  await page.getByLabel(tx('signup.pw.label')).fill(password)
  await page.getByLabel(t('signup.pw.confirm')).fill(password)
  await page.getByRole('button', { name: t('signup.continue') }).click()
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

export async function createFirstVault(page: Page, name = 'Personal') {
  await page.getByLabel(t('vaults.none.name')).fill(name)
  await page.getByRole('button', { name: t('vaults.none.create') }).click()
  await expect(itemsOrEmpty(page)).toBeVisible()
}

/** The item list, or the whole-page "Your vault is empty" state that replaces it while the vault has no items (shell frame 41;
 * the string is shell.state.empty.title in shell.ts's own catalog, which e2e/lib/t.ts does not load). */
const itemsOrEmpty = (page: Page) =>
  page.getByRole('region', { name: t('itemlist.title') }).or(page.getByRole('heading', { name: 'Your vault is empty' })).first()

/** From the welcome screen, click Sign in; if the form is already open, do nothing. Waits for either (isVisible does not wait). */
export async function openSignIn(page: Page) {
  const welcome = page.getByRole('button', { name: t('auth.welcome.signin') })
  const email = page.getByLabel(t('auth.field.email'))
  await welcome.or(email).first().waitFor()
  if (await welcome.isVisible().catch(() => false)) await welcome.click()
}

/** Email + password sign-in from the welcome screen. */
export async function signIn(page: Page, a: Pick<Account, 'email' | 'password'> & Partial<Pick<Account, 'phrase'>>, opts: { restore?: boolean } = {}) {
  await page.goto('/')
  await openSignIn(page)
  await page.getByLabel(t('auth.field.email')).fill(a.email)
  await page.getByLabel(tx('auth.field.password')).fill(a.password)
  await page.getByRole('button', { name: tx('auth.signin.submit') }).click()
  // A browser whose keys were wiped (sign-out) asks for the 12 words before it opens the vault.
  if (opts.restore && a.phrase) {
    for (let i = 0; i < 12; i++) await page.getByLabel(t('auth.phrase.word', { n: i + 1 }), { exact: true }).fill(a.phrase[i]!)
    await page.getByRole('button', { name: t('auth.phrase.submit') }).click()
  }
  await expect(itemsOrEmpty(page)).toBeVisible({ timeout: 60_000 })
}

/** A second browser context with its own storage. */
export async function newUser(browser: Browser): Promise<{ ctx: BrowserContext; page: Page }> {
  const ctx = await browser.newContext()
  return { ctx, page: await ctx.newPage() }
}

/** The lock screen's heading: "Pass is locked" (Touch ID / passkey), "Enter your password" or "Enter your PIN" (task 39 lock views). */
export const lockScreen = (p: Page) =>
  p.getByRole('heading', { name: new RegExp(`^(${['lockscreen.title', 'lockscreen.passwordTitle', 'lockscreen.pinTitle'].map((k) => t(k)).join('|')})$`) })
export const inShell = (p: Page) => p.getByRole('navigation', { name: t('shell.nav.label') })

/** Settings fill the window (no shell, no account menu): leave them first. */
async function leaveSettings(page: Page) {
  const back = page.getByRole('button', { name: t('settings.back') })
  if (await back.isVisible().catch(() => false)) await back.click()
}

/** The sidebar footer's lock button (shell.ts accountFooter; the account menu no longer has Lock). */
export async function lockNow(page: Page) {
  await leaveSettings(page)
  await page.locator('.acct').getByRole('button', { name: 'Lock now', exact: true }).click() // shell.lock, in shell.ts's own catalog (not loaded by t.ts)
  await expect(lockScreen(page)).toBeVisible()
}

export async function unlockWithPassword(page: Page, password: string) {
  await page.getByLabel(tx('lockscreen.password')).or(page.getByLabel(tx('lockscreen.accountPassword'))).first().fill(password)
  await page.getByRole('button', { name: tx('lockscreen.unlock') }).click()
  await expect(inShell(page)).toBeVisible({ timeout: 60_000 })
}

export async function typePin(page: Page, pin: string) {
  for (let i = 0; i < pin.length; i++) await page.getByLabel(t('lockscreen.pinDigit', { n: i + 1 })).fill(pin[i]!)
}

/** The old section names (settings.nav.*) map onto the seven panes of the settings rail (set2.nav.*, task 35). */
const RAIL_OF: Record<string, string> = { autolock: 'autolock', security: 'account', account: 'account', devices: 'account', general: 'appearance', autofill: 'autofill', data: 'data', desktop: 'desktop' }
const railLabel = (section: string) => {
  const old = Object.keys(RAIL_OF).find((k) => t(`settings.nav.${k}`) === section)
  return old ? t(`set2.nav.${RAIL_OF[old]}`) : section
}

/** Settings open from the account menu in the sidebar footer (shell.ts accountFooter). `section`: a rail label, or an old settings.nav.* label. */
export async function gotoSettings(page: Page, section?: string) {
  const nav = page.getByRole('navigation', { name: t('settings.nav.label') })
  if (!(await nav.isVisible().catch(() => false))) { // already in Settings: just switch the section
    await page.getByRole('button', { name: t('shell.account.menu') }).click()
    await page.getByRole('menuitem', { name: t('shell.settings') }).click()
    await nav.waitFor()
  }
  if (section) await nav.getByRole('button', { name: railLabel(section) }).click()
}

export async function openTool(page: Page, key: string) {
  await page.getByRole('navigation', { name: t('shell.nav.label') }).getByRole('button', { name: t(key) }).first().click()
}

/** New item of `type` (shell.new.<type> menu entry), title filled, optional fields by label regex, saved. */
/** The editor's submit button: Save, or Done for a note (editor.ts). */
export const saveButton = (page: Page) => page.getByRole('button', { name: new RegExp(`^(${t('editor.save')}|${t('editor.done')})$`) })

/** The + menu (ui.ts typeMenu) offers these six types by their type word; every other type is picked in the editor's More menu. */
const MENU_WORD: Partial<Record<ItemType, string>> = { login: 'Login', note: 'Note', card: 'Card', identity: 'Identity', passkey: 'Passkey', ssh: 'Server' }

export async function createItem(page: Page, newKey: string, title: string, fields: [RegExp, string][] = []) {
  const type = newKey.replace(/^shell\.new\./, '') as ItemType
  await page.getByRole('button', { name: t('shell.newItem') }).first().click()
  await page.getByRole('menuitem', { name: MENU_WORD[type] ?? MENU_WORD.login!, exact: true }).click()
  if (!MENU_WORD[type]) {
    await page.getByRole('group', { name: t('editor.type.menu') }).getByRole('button', { name: t('editor.type.more') }).click()
    await page.getByRole('menuitem', { name: TYPE_LABEL[type], exact: true }).click()
  }
  // The editor can redraw once after it opens (vault switch, type menu) and drop what was typed: fill until the title holds.
  const titleIn = page.getByLabel(t('editor.title'))
  await titleIn.waitFor()
  await page.waitForTimeout(300)
  const fill = async () => { await titleIn.fill(title); for (const [label, value] of fields) await page.getByLabel(label).first().fill(value) }
  for (let i = 0; i < 4; i++) { await fill(); await page.waitForTimeout(200); if ((await titleIn.inputValue().catch(() => '')) === title) break }
  await saveButton(page).click()
  await expect(page.getByText(title).first()).toBeVisible()
}

export const openItem = (page: Page, title: string) => page.getByRole('region', { name: t('itemlist.title') }).getByText(title).first().click()

/** Records every request the page makes (method, url, body) for the no-secret assertions. */
export function recordRequests(ctx: BrowserContext): { all: { method: string; url: string; body: string }[] } {
  const all: { method: string; url: string; body: string }[] = []
  const on = (r: Request) => {
    if (!/localhost|127\.0\.0\.1/.test(new URL(r.url()).host)) return
    all.push({ method: r.method(), url: r.url(), body: r.postData() ?? '' })
  }
  const watch = (p: Page) => p.on('request', on)
  ctx.pages().forEach(watch)
  ctx.on('page', watch)
  return { all }
}

/** Reads the clipboard (grants permission on the context first). */
export async function clipboard(page: Page): Promise<string> {
  return page.evaluate(() => navigator.clipboard.readText())
}
