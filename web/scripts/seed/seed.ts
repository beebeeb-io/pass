// Seeds the local Pass stack THROUGH THE REAL WEB APP (headless Chromium -> real API; all crypto runs in the wasm client).
// Localhost only. Run by `pass-local.sh up`; writes dev credentials to PASS_SEED_OUT. Dev accounts, not real ones.
//   A  pf-a@example.com  3 vaults (Personal, Work, Family), ~42 items of every type (incl. one flagged by each password-health
//                        check), favourites, trash, history, an attachment, a vault + an item shared by B, an emergency contact (B),
//                        a pending emergency invite, a contact (E) who has asked for access, one used-up Send link
//   B  pf-b@example.com  owns "Studio" (shared whole with A) and "Solo" (one item shared with A)
//   C  pf-c@example.com  plain account; the local API grants Pass to everyone (BB_PASS_FOR_ALL), see the README for not-enabled
import { chromium, expect, type Browser, type Page } from '@playwright/test'
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { createItem, createFirstVault, openItem, openTool, unlockWithPassword, PASSWORD } from '../../e2e/lib/app.ts'
import { t, tx } from '../../e2e/lib/t.ts'
import { FILE_PASSWORD, VAULTS, writeBeebeebFile } from './data.ts'

const WEB = process.env.PASS_WEB_URL ?? 'http://localhost:5175'
const OUT = process.env.PASS_SEED_OUT ?? join(import.meta.dir, 'seed.json')
if (!/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(WEB)) throw new Error('seed runs on localhost only')
const SUFFIX = process.env.PASS_SEED_SUFFIX ?? ''
const mail = (id: string) => `pf-${id}${SUFFIX}@example.com`
const tmp = join(dirname(OUT), 'seed-files')
mkdirSync(tmp, { recursive: true })
const MAILPIT = process.env.E2E_MAILPIT_URL ?? 'http://localhost:8026'
/** The sign-up code mailed to `email` (Mailpit REST). Invite mails to the same address are skipped by subject. */
async function mailCode(email: string): Promise<string> {
  for (let i = 0; i < 60; i++) {
    const { messages } = (await (await fetch(`${MAILPIT}/api/v1/search?query=${encodeURIComponent('to:' + email)}`)).json()) as { messages: { ID: string; Subject: string }[] }
    const m = messages.find((x) => /verify/i.test(x.Subject))
    if (m) {
      const text = ((await (await fetch(`${MAILPIT}/api/v1/message/${m.ID}`)).json()) as { Text: string }).Text
      const code = /\b(\d{6,8})\b/.exec(text.replaceAll(email, ''))?.[1]
      if (code) return code
    }
    await new Promise((r) => setTimeout(r, 500))
  }
  throw new Error(`no verification mail for ${email}`)
}
const log = (m: string) => console.log(`  seed: ${m}`)

type Acct = { email: string; password: string; phrase: string[] }

async function signUp(page: Page, email: string): Promise<Acct> {
  await page.goto('/')
  await page.getByRole('button', { name: t('auth.welcome.create') }).click()
  await page.getByLabel(t('signup.email.label')).fill(email)
  await page.getByRole('button', { name: t('signup.continue') }).click()
  await page.getByLabel(t('signup.verify.label')).fill(await mailCode(email))
  const cont = page.getByRole('button', { name: t('signup.continue') })
  if (await cont.isVisible().catch(() => false)) await cont.click()
  await page.getByLabel(t('signup.terms.agree')).check()
  await page.getByRole('button', { name: t('signup.terms.accept') }).click()
  await page.getByLabel(tx('signup.pw.label')).fill(PASSWORD)
  await page.getByLabel(t('signup.pw.confirm')).fill(PASSWORD)
  await page.getByRole('button', { name: t('signup.continue') }).click()
  await expect(page.getByRole('heading', { name: t('signup.phrase.title') })).toBeVisible()
  const phrase = await page.locator('.su-words .w').allTextContents()
  expect(phrase).toHaveLength(12)
  await page.getByLabel(t('signup.phrase.wrote')).check()
  await page.getByRole('button', { name: t('signup.phrase.wrote') }).click()
  for (const l of await page.getByLabel(/^Word \d+$/).all()) {
    const n = Number(/Word (\d+)/.exec((await l.evaluate((e) => (e as HTMLInputElement).labels?.[0]?.textContent ?? '')) ?? '')?.[1])
    await l.fill(phrase[n - 1]!)
  }
  await page.getByRole('button', { name: t('signup.continue') }).click()
  await page.getByRole('button', { name: t('signup.device.create') }).click()
  await expect(page.getByRole('heading', { name: t('signup.done.title') })).toBeVisible({ timeout: 60_000 })
  return { email, password: PASSWORD, phrase }
}

async function openPass(page: Page, firstVault: string) {
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await createFirstVault(page, firstVault)
}

async function newVault(p: Page, name: string) {
  await p.getByRole('button', { name: t('vaults.new'), exact: true }).click()
  await p.getByRole('textbox', { name: t('vaults.name'), exact: true }).fill(name)
  await p.getByRole('button', { name: t('vaults.add') }).click()
  await expect(p.getByRole('textbox', { name: t('vaults.name'), exact: true })).toHaveCount(0)
}

/** First contact: the share dialog shows the safety number and needs "The numbers match" ticked (peerMarkCompared); later shares skip it. */
async function tickMatch(p: Page) {
  const m = p.getByLabel(t('share.card.match'))
  if (await m.first().isVisible({ timeout: 5_000 }).catch(() => false)) await m.first().check()
}

/** Click Share and wait for `ok`; a wasm re-entrancy alert ("recursive use of an object", pf-217 item 7) means retry. */
async function submitShare(p: Page, ok: RegExp) {
  for (let tries = 1; ; tries++) {
    await p.getByRole('button', { name: tx('share.send') }).click()
    const sent = await p.getByText(ok).first().waitFor({ timeout: 20_000 }).then(() => true, () => false)
    if (sent) return
    if (tries >= 4) throw new Error('share failed 4 times')
    log(`share failed (try ${tries}), retrying`)
    await tickMatch(p)
  }
}

const nav = (p: Page) => p.getByRole('navigation', { name: t('shell.nav.label') })
const selectVault = (p: Page, name: string) => nav(p).getByRole('button', { name: new RegExp(`^${name}`) }).first().click()

async function importVault(page: Page, v: (typeof VAULTS)[number]) {
  const path = writeBeebeebFile(tmp, v)
  await selectVault(page, v.name)
  await openTool(page, 'shell.importExport')
  await page.getByLabel(t('import.source.search')).fill('Beebeeb')
  await page.locator('.imp-src').filter({ hasText: /Beebeeb Pass/ }).first().click()
  await page.getByLabel(t('import.file.label')).setInputFiles(path)
  await page.getByLabel(t('import.password.label')).fill(FILE_PASSWORD)
  await page.getByRole('button', { name: t('import.password.open') }).click()
  const commit = page.getByRole('button', { name: /^Import \d+ items? into/ })
  await expect(commit).toContainText(v.name, { timeout: 60_000 })
  await commit.click()
  await expect(page.getByRole('heading', { name: /Import finished|Imported with some items left out/ })).toBeVisible({ timeout: 120_000 })
  log(`imported ${v.name} (${v.items.length} items)`)
}

async function seedA(browser: Browser, b: Acct, bPage: Page) {
  const ctx = await browser.newContext({ baseURL: WEB, viewport: { width: 1440, height: 900 } })
  const page = await ctx.newPage()
  const a = await signUp(page, mail('a'))
  await openPass(page, 'Personal')
  await newVault(page, 'Work')
  await newVault(page, 'Family')
  for (const v of VAULTS) await importVault(page, v)
  await selectVault(page, 'Personal')
  await nav(page).getByRole('button', { name: t('shell.all') }).click()

  // history: one note edited twice; an attachment on a Document
  const hist = 'Meeting notes (history)'
  await createItem(page, 'shell.new.note', hist)
  for (const v of ['second draft', 'third draft']) {
    await openItem(page, hist)
    await page.getByRole('button', { name: t('item.edit'), exact: true }).click()
    await page.getByLabel(t('editor.notes')).fill(v)
    await page.getByRole('button', { name: tx('editor.save') }).click()
    await expect(page.getByRole('button', { name: t('item.edit'), exact: true })).toBeVisible()
  }
  log('history')
  const doc = 'Tenancy agreement (attachment)'
  await createItem(page, 'shell.new.document', doc)
  await openItem(page, doc)
  const att = join(tmp, 'tenancy-agreement.txt')
  writeFileSync(att, 'Seed attachment. Not a real document.\n'.repeat(200))
  // the upload can lose a race against another wasm call ("recursive use of an object", pf-217 item 7): retry a few times
  for (let tries = 1; ; tries++) {
    await page.locator('input[type=file]').setInputFiles(att)
    const ok = await page.getByText(t('attachments.added')).waitFor({ timeout: 60_000 }).then(() => true, () => false)
    if (ok) break
    if (tries >= 4) throw new Error('attachment upload failed 4 times')
    log(`attachment upload failed (try ${tries}), retrying`)
  }
  log('attachment')

  // B shares one item and the Studio vault with A (B is the owner; A accepts; B approves)
  // emergency contact: A invites B, B accepts, A confirms
  await openTool(page, 'shell.emergency')
  await page.getByRole('button', { name: t('emergency.add') }).click()
  await page.getByLabel(t('emergency.email')).fill(b.email)
  await page.getByLabel(t('emergency.wait')).fill('7')
  await page.getByRole('button', { name: t('emergency.invite') }).click()
  await expect(page.getByText(/Waiting for them to accept/).first()).toBeVisible() // a pending row shows "Invited contact", not the address
  await openTool(bPage, 'shell.emergency')
  await bPage.getByRole('button', { name: t('emergency.accept'), exact: true }).first().click()
  await expect(bPage.getByText(t('emergency.accepted'))).toBeVisible()
  await page.reload()
  await unlockWithPassword(page, a.password)
  await openTool(page, 'shell.emergency')
  await page.getByRole('button', { name: b.email }).first().click()
  await page.getByLabel(t('emergency.safety.matches')).check()
  await page.getByRole('button', { name: t('emergency.confirm'), exact: true }).click()
  await expect(page.getByRole('button', { name: t('emergency.confirm'), exact: true })).toBeHidden({ timeout: 30_000 })
  log('emergency contact')
  return { a, ctx, page }
}

async function seedB(browser: Browser) {
  const ctx = await browser.newContext({ baseURL: WEB, viewport: { width: 1440, height: 900 } })
  const page = await ctx.newPage()
  const b = await signUp(page, mail('b'))
  await openPass(page, 'Solo')
  await createItem(page, 'shell.new.login', 'Shared login (from B)', [[/username/i, 'bee'], [/^password/i, 'bee-shared-Pw1!']])
  await newVault(page, 'Studio')
  await createItem(page, 'shell.new.login', 'Studio wiki', [[/username/i, 'bee'], [/^password/i, 'studio-Pw2!']])
  await createItem(page, 'shell.new.note', 'Studio brand colours')
  log('B ready')
  return { b, ctx, page }
}

/** B (the owner) shares one item and the whole Studio vault with A. A must exist already (an unknown address only gets a mail). */
async function shareFromB(page: Page, aEmail: string) {
  const title = 'Shared login (from B)'
  await selectVault(page, 'Solo')
  await openItem(page, title)
  await page.getByRole('button', { name: t('item.act.share'), exact: true }).click()
  await page.getByLabel(t('share.email')).fill(aEmail)
  await tickMatch(page)
  await submitShare(page, /· Can view · /) // the sent notice is brief; the grant row stays
  await page.getByRole('button', { name: t('share.close'), exact: true }).click()
  await selectVault(page, 'Studio')
  await openItem(page, 'Studio wiki')
  await page.getByRole('button', { name: t('item.act.share'), exact: true }).click()
  await page.getByRole('button', { name: t('share.scope.vault'), exact: true }).click()
  await page.getByLabel(t('share.email')).fill(aEmail)
  await tickMatch(page)
  await submitShare(page, /Waiting for approval/)
  await page.getByRole('button', { name: t('share.close'), exact: true }).click()
  log('B shared an item and a vault with A')
}

/** A's extra Pass-tool data: a pending emergency invite, a second contact (E) whose access request is waiting, a used-up Send link. */
async function seedExtras(browser: Browser, a: Acct, page: Page): Promise<Acct> {
  const pending = mail('pending')
  await selectVault(page, 'Personal')
  await openTool(page, 'shell.emergency')
  await page.getByRole('button', { name: t('emergency.add') }).click()
  await page.getByLabel(t('emergency.email')).fill(pending)
  await page.getByLabel(t('emergency.wait')).fill('3')
  await page.getByRole('button', { name: t('emergency.invite') }).click()
  await expect(page.getByText(/Waiting for them to accept/).first()).toBeVisible() // a pending row shows "Invited contact", not the address
  log('pending emergency invite')

  const ectx = await browser.newContext({ baseURL: WEB, viewport: { width: 1440, height: 900 } })
  const ep = await ectx.newPage()
  const e = await signUp(ep, mail('e'))
  await openPass(ep, 'Solo')
  await openTool(page, 'shell.emergency')
  await page.getByRole('button', { name: t('emergency.add') }).click()
  await page.getByLabel(t('emergency.email')).fill(e.email)
  await page.getByLabel(t('emergency.wait')).fill('14')
  await page.getByRole('button', { name: t('emergency.invite') }).click()
  await expect(page.getByText(/Waiting for them to accept/).first()).toBeVisible() // a pending row shows "Invited contact", not the address
  await openTool(ep, 'shell.emergency')
  await ep.getByRole('button', { name: t('emergency.accept'), exact: true }).first().click()
  await expect(ep.getByText(t('emergency.accepted'))).toBeVisible()
  await page.reload()
  await unlockWithPassword(page, a.password)
  await openTool(page, 'shell.emergency')
  await page.getByRole('button', { name: e.email }).first().click()
  await page.getByLabel(t('emergency.safety.matches')).check()
  await page.getByRole('button', { name: t('emergency.confirm'), exact: true }).click()
  await expect(page.getByRole('button', { name: t('emergency.confirm'), exact: true })).toBeHidden({ timeout: 30_000 })
  await ep.reload()
  await unlockWithPassword(ep, e.password)
  await openTool(ep, 'shell.emergency')
  await ep.getByRole('button', { name: a.email }).first().click()
  await ep.getByRole('button', { name: t('emergency.request'), exact: true }).click()
  await expect(ep.getByText(t('emergency.requested'))).toBeVisible({ timeout: 30_000 })
  log('contact E has asked for emergency access')
  await ectx.close()

  // a Send link opened once with "1 time" is used up
  await selectVault(page, 'Personal')
  await openItem(page, 'Home Wi-Fi')
  await page.locator('article.item button.more:visible').first().click()
  await page.getByRole('menuitem', { name: t('item.act.send'), exact: true }).click()
  await page.getByRole('group', { name: t('send.form.opens') }).getByRole('button', { name: t('send.max.1'), exact: true }).click()
  await page.getByRole('button', { name: t('send.form.create') }).click()
  const shown = (await page.getByTestId('send-url').innerText()).trim()
  const u = new URL(shown) // the app builds links on the production origin: open the same path on the local server
  const rctx = await browser.newContext({ baseURL: WEB })
  const rp = await rctx.newPage()
  await rp.goto(new URL(u.pathname + u.hash, WEB).toString())
  await expect(rp.getByRole('heading', { name: 'Home Wi-Fi' })).toBeVisible({ timeout: 60_000 })
  await rctx.close()
  await page.getByRole('button', { name: t('send.ready.done') }).click()
  log('used-up Send link')
  return e
}

const browser = await chromium.launch()
try {
  const bs = await seedB(browser)
  const as = await seedA(browser, bs.b, bs.page)
  await shareFromB(bs.page, as.a.email)
  // A accepts the vault share, B approves it, A finishes it
  await openTool(as.page, 'shell.shared')
  await as.page.getByRole('button', { name: t('share.accept'), exact: true }).first().click()
  await bs.page.reload()
  await unlockWithPassword(bs.page, bs.b.password)
  await selectVault(bs.page, 'Studio')
  await openItem(bs.page, 'Studio wiki')
  await bs.page.getByRole('button', { name: t('item.act.share'), exact: true }).click()
  await bs.page.getByRole('button', { name: t('share.scope.vault'), exact: true }).click()
  await bs.page.getByRole('button', { name: t('share.approve') }).click() // first click opens the grantee's safety number
  await bs.page.getByLabel(t('share.card.match')).last().check() // compared (peerMarkCompared)
  await bs.page.getByRole('button', { name: t('share.approve') }).click()
  await expect(bs.page.getByText(t('share.approved'))).toBeVisible()
  await as.page.reload()
  await unlockWithPassword(as.page, as.a.password)
  await openTool(as.page, 'shell.shared')
  await as.page.getByRole('button', { name: /^Studio/ }).first().click({ timeout: 60_000 })
  for (let tries = 1; ; tries++) { // the first sync can hit the wasm re-entrancy error (pf-217 item 7): "Try again"
    if (await as.page.getByText('Studio wiki').first().waitFor({ timeout: 15_000 }).then(() => true, () => false)) break
    if (tries >= 5) throw new Error('A never saw the shared Studio vault items')
    const again = as.page.getByRole('button', { name: 'Try again' })
    if (await again.isVisible().catch(() => false)) await again.click()
    else { await as.page.reload(); await unlockWithPassword(as.page, as.a.password) }
    await selectVault(as.page, 'Studio')
  }
  log('A accepted the vault share')
  const e = await seedExtras(browser, as.a, as.page)
  const cp = await browser.newContext({ baseURL: WEB })
  const c = await signUp(await cp.newPage(), mail('c'))
  writeFileSync(OUT, JSON.stringify({
    web: WEB,
    accounts: [
      { id: 'A', ...as.a, note: 'Pass user: vaults Personal, Work, Family; shared items from B; B is the emergency contact' },
      { id: 'B', ...bs.b, note: 'shares item + vault Studio with A; emergency contact of A' },
      { id: 'E', ...e, note: 'emergency contact of A whose access request is waiting (grantor view of a requested grant)' },
      { id: 'C', ...c, note: 'plain account (the local API grants Pass to all; stub /pass 403 for the not-enabled screen)' },
    ],
  }, null, 2), { mode: 0o600 })
  log(`wrote ${OUT}`)
} catch (e) {
  for (const [i, c] of browser.contexts().entries()) for (const [j, pg] of c.pages().entries()) await pg.screenshot({ path: join(tmp, `fail-${i}-${j}.png`) }).catch(() => {})
  throw e
} finally {
  await browser.close()
}
