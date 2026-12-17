// The screen and state inventory of the Pass web app, with the Playwright steps that reach each state on the 00a local stack.
// One entry = one state. A screen (e.g. "sign-in") has several states (empty, wrong password, offline ...). capture.ts shoots
// every state in light and dark at 1440x900 and 390x844 (viewport only changes CSS, so a state is reached once).
// Sessions (see capture.ts): anon = fresh browser per state; signup = one fresh account walked step by step; a = signed in as
// account A (3 vaults, every item type, trash, history, attachment, shares from B); c-stub = account C with Pass stubbed off.
import { expect, type BrowserContext, type Page } from '@playwright/test'
import { createHash } from 'node:crypto'
import { createItem, signIn, openItem as openItemE, gotoSettings, lockNow, mailCode, openTool, PASSWORD, rnd, typePin, unlockWithPassword, createFirstVault, signUpWithVault } from '../e2e/lib/app.ts'
import { addVirtualAuthenticator } from '../e2e/lib/webauthn.ts'
import { STATE_DIR, VIEWPORTS, dismissOffer, editClick, list, nav, newItemMenu, openRow, selectVault, sleep, stub, t, tx, type Acct, type Ctx, type State } from './lib.ts'

const S: State[] = []
/** The lock screen's heading: password, PIN or passkey variant (lockscreen.ts). */
const LOCKED = /^(Pass is locked|Enter your password|Enter your PIN)$/
const add = (s: State) => { S.push({ ...s }) }
const MOBILE = ['mobile' as const]

// ---------------------------------------------------------------------------------------------------------------- auth
const welcome = async (p: Page) => { await p.goto('/'); await expect(p.getByRole('button', { name: t('auth.welcome.signin') })).toBeVisible() }
const signinForm = async (p: Page) => { await welcome(p); await p.getByRole('button', { name: t('auth.welcome.signin') }).click(); await expect(p.getByLabel(t('auth.field.email'))).toBeVisible() }
const fillSignin = async (p: Page, email: string, pw: string) => { await p.getByLabel(t('auth.field.email')).fill(email); await p.getByLabel(tx('auth.field.password')).fill(pw) }
const submitSignin = (p: Page) => p.getByRole('button', { name: tx('auth.signin.submit') }).click()
const errBanner = (p: Page) => p.locator('.auth-err, .auth-banner, [role=alert]').first()

add({ id: 'auth-welcome', group: 'auth', screen: 'welcome', state: 'first run, beta mark on the lockup', session: 'anon', frame: 'PI-A01', reach: async (c) => { await welcome(c.page) } })
add({ id: 'auth-signin-empty', group: 'auth', screen: 'sign-in', state: 'empty form', session: 'anon', frame: 'PI-A02', reach: async (c) => { await signinForm(c.page) } })
add({ id: 'auth-signin-email-missing', group: 'auth', screen: 'sign-in', state: 'other-device sign-in without an email', session: 'anon', reach: async (c) => { await signinForm(c.page); await c.page.getByRole('button', { name: t('auth.signin.device') }).click(); await expect(c.page.getByText(t('auth.err.email'))).toBeVisible() } })
add({ id: 'auth-signin-working', group: 'auth', screen: 'sign-in', state: 'working (request held open)', session: 'anon', frame: 'PI-A18', reach: async (c) => {
  await c.ctx.route('**/api/v1/opaque/login-start', async (r) => { await sleep(20000); await r.abort() })
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page); await expect(c.page.getByText(t('auth.signin.working'))).toBeVisible()
} })
add({ id: 'auth-signin-wrong', group: 'auth', screen: 'sign-in', state: 'wrong email or password', session: 'anon', frame: 'PI-A19', reach: async (c) => {
  await signinForm(c.page); await fillSignin(c.page, c.A.email, 'not the password 42!'); await submitSignin(c.page); await expect(c.page.getByText(t('auth.err.wrong'))).toBeVisible({ timeout: 30000 })
} })
add({ id: 'auth-signin-offline', group: 'auth', screen: 'sign-in', state: 'offline', session: 'anon', frame: 'PI-A20', reach: async (c) => {
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await c.ctx.setOffline(true); await submitSignin(c.page); await expect(c.page.getByText(t('auth.err.offline.title')).first()).toBeVisible()
} })
add({ id: 'auth-signin-rate', group: 'auth', screen: 'sign-in', state: 'rate limited (429, wait counter)', session: 'anon', frame: 'PI-A21', reach: async (c) => {
  await stub(c.ctx, '**/api/v1/opaque/login-start', 429, { error: 'rate_limited', message: 'rate limited', retry_after: 30 })
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page); await expect(c.page.getByText(/Too many tries/)).toBeVisible()
} })
add({ id: 'auth-signin-locked', group: 'auth', screen: 'sign-in', state: 'account locked', session: 'anon', frame: 'PI-A22', reach: async (c) => {
  await stub(c.ctx, '**/api/v1/opaque/login-start', 423, { error: 'account_locked', message: 'account locked' })
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page); await expect(c.page.getByText(t('auth.err.locked.info'))).toBeVisible()
} })
add({ id: 'auth-signin-deleted', group: 'auth', screen: 'sign-in', state: 'account deleted', session: 'anon', frame: 'PI-A63', reach: async (c) => {
  await stub(c.ctx, '**/api/v1/opaque/login-start', 410, { error: 'account_deleted', message: 'account deleted' })
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page); await expect(c.page.getByText(t('auth.err.deleted'))).toBeVisible()
} })
add({ id: 'auth-signin-password-shown', group: 'auth', screen: 'sign-in', state: 'password revealed', session: 'anon', reach: async (c) => {
  await signinForm(c.page); await fillSignin(c.page, c.A.email, 'example-only'); await c.page.getByRole('button', { name: t('auth.field.show') }).click()
} })
add({ id: 'auth-2fa-code', group: 'auth', screen: 'two-factor', state: 'code after the password', session: 'anon', frame: 'PI-A26', reach: async (c) => {
  await stub(c.ctx, '**/api/v1/opaque/login-finish', 200, { requires_2fa: true, partial_token: 'pf-fidelity-partial' })
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page); await expect(c.page.getByRole('heading', { name: t('auth.twofa.title') })).toBeVisible({ timeout: 30000 })
  c.mem.twofa = true
} })
add({ id: 'auth-2fa-wrong', group: 'auth', screen: 'two-factor', state: 'wrong code', session: 'anon', frame: 'PI-A27', reach: async (c) => {
  await stub(c.ctx, '**/api/v1/opaque/login-finish', 200, { requires_2fa: true, partial_token: 'pf-fidelity-partial' })
  await stub(c.ctx, '**/api/v1/auth/2fa/verify', 401, { error: 'invalid_code' })
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page)
  await c.page.getByLabel(tx('auth.twofa.digit', { n: 1 }), { exact: true }).click(); await c.page.keyboard.type('123456'); await expect(c.page.getByText(t('auth.twofa.wrong.title'))).toBeVisible({ timeout: 15000 })
} })
add({ id: 'auth-2fa-backup', group: 'auth', screen: 'two-factor', state: 'backup code', session: 'anon', frame: 'PI-A28', reach: async (c) => {
  await stub(c.ctx, '**/api/v1/opaque/login-finish', 200, { requires_2fa: true, partial_token: 'pf-fidelity-partial' })
  await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page)
  await c.page.getByRole('button', { name: t('auth.twofa.useBackup') }).click(); await expect(c.page.getByText(t('auth.twofa.backup.hint'))).toBeVisible()
} })
const toPhrase = async (c: Ctx) => { await signinForm(c.page); await fillSignin(c.page, c.A.email, c.A.password); await submitSignin(c.page); await expect(c.page.getByRole('heading', { name: t('auth.phrase.title') })).toBeVisible({ timeout: 60000 }) }
add({ id: 'auth-phrase-setup', group: 'auth', screen: 'set-up-this-device', state: 'new browser, 12 words', session: 'anon', frame: 'PI-A23', reach: toPhrase })
add({ id: 'auth-phrase-wrong', group: 'auth', screen: 'set-up-this-device', state: 'wrong phrase', session: 'anon', frame: 'PI-A24', reach: async (c) => {
  await toPhrase(c)
  for (let i = 0; i < 12; i++) await c.page.getByLabel(t('auth.phrase.word', { n: i + 1 }), { exact: true }).fill(['abandon', 'ability', 'able', 'about', 'above', 'absent', 'absorb', 'abstract', 'absurd', 'abuse', 'access', 'accident'][i]!)
  await c.page.getByRole('button', { name: t('auth.phrase.submit') }).click(); await expect(c.page.getByText(t('auth.phrase.wrong'))).toBeVisible({ timeout: 30000 })
} })
add({ id: 'auth-phrase-lost', group: 'auth', screen: 'set-up-this-device', state: 'lost the phrase, exits', session: 'anon', frame: 'PI-A25', reach: async (c) => {
  await toPhrase(c); await c.page.getByRole('button', { name: t('auth.phrase.lost') }).click(); await expect(c.page.getByRole('heading', { name: t('auth.lost.title') })).toBeVisible()
} })
add({ id: 'auth-link-waiting', group: 'auth', screen: 'sign-in-another-device', state: 'code shown, waiting for approval', session: 'anon', frame: 'PI-A07', reach: async (c) => {
  await toPhrase(c); await c.page.getByRole('button', { name: t('auth.phrase.approve') }).click(); await expect(c.page.getByText(t('link.waiting')).first()).toBeVisible({ timeout: 30000 })
} })
add({ id: 'recover-options', group: 'recover', screen: 'recovery', state: 'options', session: 'anon', frame: 'PI-A45', reach: async (c) => { await signinForm(c.page); await c.page.getByRole('button', { name: t('auth.signin.forgot') }).click(); await expect(c.page.getByRole('heading', { name: t('recover.title') })).toBeVisible() } })
const recoverOpt = async (c: Ctx, key: string) => { await signinForm(c.page); await c.page.getByRole('button', { name: t('auth.signin.forgot') }).click(); await c.page.getByRole('button', { name: new RegExp(t(key)) }).first().click() }
add({ id: 'recover-dead-end', group: 'recover', screen: 'recovery', state: 'neither phrase nor device', session: 'anon', frame: 'PI-A46', reach: async (c) => { await recoverOpt(c, 'recover.opt.neither.go'); await expect(c.page.getByRole('heading', { name: t('recover.dead.title') })).toBeVisible() } })
add({ id: 'recover-phrase', group: 'recover', screen: 'recovery', state: 'email and master key form', session: 'anon', frame: 'PI-A47', reach: async (c) => { await recoverOpt(c, 'recover.opt.phrase.go'); await expect(c.page.getByRole('heading', { name: t('recover.phrase.title') })).toBeVisible() } })
add({ id: 'recover-phrase-wrong', group: 'recover', screen: 'recovery', state: 'master key not accepted', session: 'anon', frame: 'PI-A48', reach: async (c) => {
  await recoverOpt(c, 'recover.opt.phrase.go'); await c.page.getByLabel(t('recover.email')).fill(c.A.email)
  for (const [i, w] of 'abandon ability able about above absent absorb abstract absurd abuse access accident'.split(' ').entries()) await c.page.getByLabel(t('recover.phrase') + ' ' + (i + 1), { exact: true }).fill(w)
  await c.page.getByRole('button', { name: t('recover.phrase.go') }).click(); await expect(c.page.getByText(t('recover.phrase.wrong'))).toBeVisible({ timeout: 30000 })
} })
// "Recover: new password" and "done" need the real phrase of a throwaway account; they use the signup session below (recover-pw-*).

// ---------------------------------------------------------------------------------------------------------------- sign-up (one fresh account, walked step by step)
type SU = { cur: number; email?: string; pw?: string; phrase?: string[] }
const su = (c: Ctx): SU => (c.mem.su ??= { cur: -1 }) as SU
const STEPS = ['email', 'verify', 'terms', 'phrase', 'confirm', 'password', 'device', 'done', 'vault-none', 'vault-empty'] as const
type Step = (typeof STEPS)[number]
async function enter(c: Ctx, step: Step) {
  const p = c.page, s = su(c)
  const cont = () => p.getByRole('button', { name: /^(Continue|Send the code|Verify|Confirm)$/ })
  switch (step) {
    case 'email': await p.goto('/'); await p.getByRole('button', { name: t('auth.welcome.create') }).click(); await expect(p.getByLabel(t('signup.email.label'))).toBeVisible(); break
    case 'verify': s.email = `pf-cap-${rnd()}@example.com`; await p.getByLabel(t('signup.email.label')).fill(s.email); await cont().click(); await expect(p.getByLabel(/-digit code$/)).toBeVisible(); break
    case 'terms': await p.getByLabel(/-digit code$/).fill(await mailCode(s.email!)); if (await cont().isVisible().catch(() => false)) await cont().click(); await expect(p.getByLabel(t('signup.terms.agree'))).toBeVisible(); break
    case 'phrase': await p.getByLabel(t('signup.terms.agree')).check(); await p.getByLabel(t('signup.terms.know')).check(); await p.getByRole('button', { name: t('signup.continue') }).click()
      await expect(p.getByRole('heading', { name: t('signup.phrase.title') })).toBeVisible(); s.phrase = await p.locator('.su-words .w').allTextContents(); break
    case 'confirm': await p.getByLabel(t('signup.phrase.wrote')).check(); await p.getByRole('button', { name: t('signup.phrase.go') }).click(); await expect(p.getByRole('heading', { name: t('signup.confirm.title') })).toBeVisible(); break
    case 'password': for (const l of await p.getByLabel(/^Word \d+$/).all()) {
        const n = Number(/Word (\d+)/.exec((await l.evaluate((e) => (e as HTMLInputElement).labels?.[0]?.textContent ?? '')) ?? '')?.[1]); await l.fill(s.phrase![n - 1]!)
      }
      await cont().click(); await expect(p.getByLabel(tx('signup.pw.label'))).toBeVisible(); break
    case 'device': s.pw = PASSWORD; await p.getByLabel(tx('signup.pw.label')).fill(s.pw); await p.getByLabel(t('signup.pw.confirm')).fill(s.pw); await cont().click(); await expect(p.getByRole('heading', { name: t('signup.device.title') })).toBeVisible(); break
    case 'done': await p.getByRole('button', { name: t('signup.device.create') }).click(); await expect(p.getByRole('heading', { name: t('signup.done.title') })).toBeVisible({ timeout: 90000 }); break
    case 'vault-none': await p.getByRole('button', { name: t('signup.done.open') }).click(); await expect(p.getByLabel(t('vaults.none.name'))).toBeVisible({ timeout: 60000 }); break
    case 'vault-empty': await createFirstVault(p, 'Capture'); break
  }
}
async function reachSu(c: Ctx, to: Step) {
  const s = su(c), target = STEPS.indexOf(to)
  if (s.cur > target) throw new Error('sign-up walk is one-way: states must run in inventory order')
  while (s.cur < target) { await enter(c, STEPS[s.cur + 1]!); s.cur++ }
}
const suState = (id: string, screen: string, state: string, to: Step, frame?: string, extra?: (c: Ctx) => Promise<void>) =>
  add({ id: `signup-${id}`, group: 'signup', screen, state, session: 'signup', frame, reach: async (c) => { await reachSu(c, to); await extra?.(c) } })
const cont = (p: Page) => p.getByRole('button', { name: /^(Continue|Send the code|Verify|Confirm)$/ })
suState('email', 'sign-up-email', 'step 1 of 6', 'email', 'PI-A31')
suState('email-invalid', 'sign-up-email', 'invalid address', 'email', undefined, async (c) => { await c.page.getByLabel(t('signup.email.label')).fill('not-an-email'); await cont(c.page).click(); await expect(c.page.getByText(t('signup.email.invalid'))).toBeVisible() })
suState('verify', 'sign-up-verify', 'step 2 of 6', 'verify', 'PI-A32')
suState('verify-wrong', 'sign-up-verify', 'wrong or expired code', 'verify', 'PI-A33', async (c) => { await c.page.getByLabel(/-digit code$/).fill('00000000'); await cont(c.page).click(); await expect(c.page.getByText(t('signup.verify.wrong'))).toBeVisible({ timeout: 15000 }) })
suState('verify-resent', 'sign-up-verify', 'new code sent', 'verify', 'PI-A34', async (c) => { await c.page.getByRole('button', { name: t('signup.verify.resend') }).click({ timeout: 60000 }); await expect(c.page.getByText(t('signup.verify.resent'))).toBeVisible({ timeout: 15000 }) })
suState('terms', 'sign-up-terms', 'step 3 of 6', 'terms', 'PI-A35')
suState('phrase', 'sign-up-master-key', 'step 4 of 6, master key shown once', 'phrase', 'PI-A39')
suState('confirm', 'sign-up-master-key', 'confirm three words', 'confirm', 'PI-A40')
suState('confirm-wrong', 'sign-up-master-key', 'words do not match', 'confirm', 'PI-A41', async (c) => {
  for (const l of await c.page.getByLabel(/^Word \d+$/).all()) await l.fill('wrong')
  await cont(c.page).click(); await expect(c.page.getByText(t('signup.confirm.wrong')).first()).toBeVisible()
})
suState('password', 'sign-up-password', 'step 5 of 6', 'password', 'PI-A36')
const pwTry = (pw: string, conf: string, msg: string) => async (c: Ctx) => { await c.page.getByLabel(tx('signup.pw.label')).fill(pw); await c.page.getByLabel(t('signup.pw.confirm')).fill(conf); await cont(c.page).click(); await expect(c.page.getByText(t(msg)).first()).toBeVisible({ timeout: 20000 }) }
suState('password-short', 'sign-up-password', 'too short', 'password', 'PI-A37', async (c) => { await c.page.getByLabel(tx('signup.pw.label')).fill('short1!'); await expect(c.page.getByText(/more\./)).toBeVisible() })
suState('password-weak', 'sign-up-password', 'too easy to guess', 'password', undefined, async (c) => { await c.page.getByLabel(tx('signup.pw.label')).fill('passwordpassword'); await expect(c.page.getByText(t('signup.pw.easy'))).toBeVisible({ timeout: 15000 }) })
suState('password-mismatch', 'sign-up-password', 'confirmation differs', 'password', undefined, pwTry('correct horse battery staple 42!', 'something else entirely 42!', 'signup.pw.mismatch'))
suState('password-breached', 'sign-up-password', 'found in a breach (breach range answered by a stub)', 'password', 'PI-A38', async (c) => {
  await c.ctx.route('**/api/v1/auth/pwned-range/*', (r) => { const sfx = createHash('sha1').update(PASSWORD).digest('hex').toUpperCase().slice(5); return r.fulfill({ status: 200, contentType: 'text/plain', body: `${sfx}:4821\r\n` }) })
  await pwTry(PASSWORD, PASSWORD, 'signup.pw.breached')(c); await c.ctx.unroute('**/api/v1/auth/pwned-range/*')
})
suState('device', 'sign-up-device', 'step 6 of 6, name this device', 'device', 'PI-A42')
suState('done', 'sign-up-done', "you're in", 'done', 'PI-A44')
suState('vault-none', 'first-vault', 'no vault yet', 'vault-none')
suState('vault-empty', 'item-list', 'empty vault (first run)', 'vault-empty', undefined, async (c) => { await expect(c.page.getByText('Your vault is empty')).toBeVisible() })
const emptyView = (id: string, key: string, msg: string, state: string) => add({ id, group: 'vault', screen: 'item-list', state, session: 'signup', reach: async (c) => { await reachSu(c, 'vault-empty'); await navMore(c.page, key); await expect(c.page.getByText(t(msg)).first()).toBeVisible() } })
async function navMore(p: Page, key: string) {
  // Favourites, archive and trash moved into the vault picker menu (shell.ts vaultPicker): no sidebar "More" any more.
  await nav(p).getByRole('button', { name: 'Choose a vault' }).click() // shell.vault.pick lives in shell.ts's own catalog, not t.ts
  await p.getByRole('menuitem', { name: new RegExp('^' + t(key)) }).first().click()
}
emptyView('list-empty-favourites', 'shell.favorites', 'itemlist.emptyFav', 'favourites, empty')
emptyView('list-empty-archive', 'shell.archive', 'itemlist.emptyArchive', 'archive, empty')
emptyView('list-empty-trash', 'shell.trash', 'itemlist.emptyTrash', 'trash, empty')
add({ id: 'list-search-empty-vault', group: 'vault', screen: 'item-list', state: 'search with no result', session: 'signup', reach: async (c) => { await reachSu(c, 'vault-empty'); await nav(c.page).getByRole('button', { name: t('shell.all') }).first().click(); await c.page.locator('.topbar .searchbox input').fill('zzzz'); await expect(c.page.getByText(/Nothing matches/).first()).toBeVisible() } })
add({ id: 'shared-with-me-empty', group: 'social', screen: 'shared-with-me', state: 'nothing shared with this account yet', session: 'signup', reach: async (c) => {
  await reachSu(c, 'vault-empty'); await openTool(c.page, 'shell.shared'); await expect(c.page.getByText(t('share.shared.sub'))).toBeVisible(); await sleep(600)
} })
add({ id: 'import-result', group: 'tools', screen: 'import', state: 'finished: items imported into the empty vault (Beebeeb Pass file from the seed)', session: 'signup', reach: async (c) => {
  await reachSu(c, 'vault-empty'); await openTool(c.page, 'shell.importExport'); await c.page.getByRole('button', { name: /Beebeeb Pass/ }).first().click()
  await c.page.locator('input[type=file]').setInputFiles(`${STATE_DIR}/seed-files/seed-Family.zip`); await expect(c.page.getByText(t('import.password.title'))).toBeVisible({ timeout: 20000 })
  await c.page.getByLabel(t('import.password.label')).fill('seed-file-password-dev'); await c.page.getByRole('button', { name: t('import.password.open') }).click()
  await c.page.getByRole('button', { name: /^Import \d+ items? into/ }).click({ timeout: 60000 })
  await expect(c.page.getByRole('heading', { name: t('import.result.title') })).toBeVisible({ timeout: 120000 })
} })
add({ id: 'recover-new-password', group: 'recover', screen: 'recovery', state: 'new password after the phrase is verified', session: 'anon', frame: 'PI-A49', reach: async (c) => {
  await recoverOpt(c, 'recover.opt.phrase.go'); await c.page.getByLabel(t('recover.email')).fill(c.A.email); for (const [i, w] of c.A.phrase.entries()) await c.page.getByLabel(t('recover.phrase') + ' ' + (i + 1), { exact: true }).fill(w)
  await c.page.getByRole('button', { name: t('recover.phrase.go') }).click(); await expect(c.page.getByRole('heading', { name: t('recover.pw.title') })).toBeVisible({ timeout: 60000 })
  // never submitted: account A keeps its password
} })

// ---------------------------------------------------------------------------------------------------------------- not enabled
add({ id: 'notenabled', group: 'system', screen: 'not-enabled', state: 'signed in, Pass is off for the account (closed beta)', session: 'c-stub', reach: async (c) => {
  await expect(c.page.getByRole('button', { name: /^Check again$/ })).toBeVisible()
} })

// ---------------------------------------------------------------------------------------------------------------- signed-in (account A)
const a = (s: Omit<State, 'session'>) => add({ ...s, session: 'a' })
const SENTINEL: Record<string, string> = { Personal: 'Northwind Mail', Work: 'Cloud console', Family: 'Family photos' }
const home = async (c: Ctx, vault = 'Personal') => {
  for (let i = 0; i < 3; i++) { // the vault click and the All items click race the vault load: retry until the vault's own item is listed
    await selectVault(c.page, vault); await nav(c.page).getByRole('button', { name: t('shell.all') }).click()
    if (await list(c.page).getByText(SENTINEL[vault]!).first().isVisible({ timeout: 5000 }).catch(() => false)) return
  }
  await expect(list(c.page).getByText(SENTINEL[vault]!).first()).toBeVisible()
}
const openItem = async (c: Ctx, vault: string, title: string) => { await home(c, vault); await openRow(c.page, title) }

a({ id: 'vault-all-personal', group: 'vault', screen: 'item-list', state: 'full vault, all items, pinned section, letter rail', reach: async (c) => { await home(c) } })
a({ id: 'vault-all-work', group: 'vault', screen: 'item-list', state: 'second vault', reach: async (c) => { await home(c, 'Work') } })
a({ id: 'vault-all-family', group: 'vault', screen: 'item-list', state: 'third vault', reach: async (c) => { await home(c, 'Family') } })
// A fresh browser (no local copy of the vault) signs in while the item list request is held: the shell shows with dashes for counts and the list is loading.
add({ id: 'list-skeleton', group: 'vault', screen: 'item-list', state: 'loading skeleton (item list request held open)', session: 'anon', reach: async (c) => {
  await c.ctx.route('**/api/v1/pass/vaults/*/items*', async (r) => { await sleep(25000); await r.continue().catch(() => {}) })
  await signIn(c.page, c.A, { restore: true }); await sleep(400)
} })
a({ id: 'list-search-results', group: 'vault', screen: 'item-list', state: 'search with results', reach: async (c) => { await home(c); await c.page.locator('.topbar .searchbox input').fill('bank'); await sleep(900); await expect(list(c.page).locator('.il-row')).toHaveCount(1) } })
a({ id: 'list-search-none', group: 'vault', screen: 'item-list', state: 'search, nothing matches', reach: async (c) => { await home(c); await c.page.locator('.topbar .searchbox input').fill('zzzzqq'); await expect(c.page.getByText(/Nothing matches/).first()).toBeVisible() } })
a({ id: 'list-favourites', group: 'vault', screen: 'item-list', state: 'favourites', reach: async (c) => { await home(c); await navMore(c.page, 'shell.favorites'); await sleep(400) } })
a({ id: 'list-archive', group: 'vault', screen: 'item-list', state: 'archive', reach: async (c) => { await home(c, 'Work'); await navMore(c.page, 'shell.archive'); await sleep(400) } })
a({ id: 'list-trash', group: 'trash', screen: 'trash', state: 'trash with items, days left, empty-trash button', reach: async (c) => { await home(c); await navMore(c.page, 'shell.trash'); await expect(c.page.getByText(t('itemlist.trashNote'))).toBeVisible() } })
a({ id: 'list-trash-row-menu', group: 'trash', screen: 'trash', state: 'row menu (restore, delete forever)', reach: async (c) => { await home(c); await navMore(c.page, 'shell.trash'); await c.page.getByRole('button', { name: t('itemlist.more') }).first().click(); await expect(c.page.getByRole('menuitem', { name: t('itemlist.restore') })).toBeVisible() } })
a({ id: 'list-trash-confirm-empty', group: 'trash', screen: 'trash', state: 'empty trash clicked: the confirm dialog', reach: async (c) => { await home(c); await navMore(c.page, 'shell.trash'); await c.page.getByRole('button', { name: t('itemlist.emptyTrashBtn') }).click(); await expect(c.page.getByRole('alertdialog')).toBeVisible(); await sleep(400) } })
for (const [id, key] of [['logins', 'shell.type.login'], ['notes', 'shell.type.note'], ['cards', 'shell.type.card']] as const)
  a({ id: `list-type-${id}`, group: 'vault', screen: 'item-list', state: `filtered by type ${id}`, reach: async (c) => { await home(c); await nav(c.page).getByRole('button', { name: new RegExp(`^${t(key)}`) }).first().click(); await sleep(300) } })
a({ id: 'list-row-menu', group: 'vault', screen: 'item-list', state: 'row actions menu open', reach: async (c) => { await home(c); await c.page.getByRole('button', { name: t('itemlist.more') }).first().click(); await expect(c.page.getByRole('menu', { name: t('itemlist.menu') })).toBeVisible() } })
a({ id: 'shell-new-item-menu', group: 'vault', screen: 'item-list', state: 'new item type menu', reach: async (c) => { await home(c); await newItemMenu(c.page); await expect(c.page.getByRole('menuitem', { name: 'Login', exact: true })).toBeVisible() } })
a({ id: 'shell-account-menu', group: 'vault', screen: 'shell', state: 'account menu open', reach: async (c) => { await home(c); await c.page.getByRole('button', { name: t('shell.account.menu') }).click(); await expect(c.page.getByRole('menuitem', { name: t('shell.menu.signOut') })).toBeVisible() } })
a({ id: 'shell-nav-drawer', group: 'vault', screen: 'shell', state: 'mobile navigation drawer open', viewports: MOBILE, reach: async (c) => { await home(c); await c.page.setViewportSize({ width: 390, height: 844 }); await c.page.getByRole('button', { name: t('shell.nav.open'), exact: true }).click(); await sleep(400) } })
a({ id: 'cmdk-open', group: 'vault', screen: 'command-palette', state: 'open, items and commands', reach: async (c) => { await home(c); await c.page.keyboard.press('Control+k'); await expect(c.page.getByRole('dialog', { name: t('cmdk.label') })).toBeVisible() } })
a({ id: 'cmdk-query', group: 'vault', screen: 'command-palette', state: 'with a query', reach: async (c) => { await home(c); await c.page.keyboard.press('Control+k'); await c.page.getByPlaceholder(t('cmdk.placeholder')).fill('bank'); await sleep(300) } })
a({ id: 'cmdk-empty', group: 'vault', screen: 'command-palette', state: 'no match', reach: async (c) => { await home(c); await c.page.keyboard.press('Control+k'); await c.page.getByPlaceholder(t('cmdk.placeholder')).fill('zzzzqq'); await expect(c.page.getByText(t('cmdk.emptyTitle', { q: 'zzzzqq' }))).toBeVisible() } })

// item view, one per type (title from the 00a seed)
const VIEW: [string, string, string, string][] = [
  ['login', 'Personal', 'Northwind Mail', 'login with one-time code'],
  ['passkey', 'Personal', 'Cloud Notes passkey', 'passkey'],
  ['card', 'Personal', 'Visa personal', 'card (masked)'],
  ['note', 'Personal', 'Passport scan locations', 'secure note'],
  ['identity', 'Personal', 'Ada (home)', 'identity'],
  ['wifi', 'Personal', 'Home Wi-Fi', 'Wi-Fi'],
  ['password', 'Personal', 'Router admin password', 'password'],
  ['document', 'Personal', 'Tenancy agreement (attachment)', 'document with an attachment'],
  ['api', 'Work', 'Cloud API key', 'API credential'],
  ['ssh', 'Work', 'Build server', 'server (SSH)'],
  ['passport', 'Family', 'Passport (Grace)', 'passport'],
  ['licence', 'Family', 'Driver licence (Ada)', 'driver licence'],
]
for (const [id, vault, title, state] of VIEW) a({ id: `item-${id}`, group: 'item', screen: 'item-view', state, reach: async (c) => { await openItem(c, vault, title); await sleep(500) } })
a({ id: 'item-login-revealed', group: 'item', screen: 'item-view', state: 'login, password revealed', reach: async (c) => { await openItem(c, 'Personal', 'Northwind Mail'); await c.page.getByRole('button', { name: /^Show / }).first().click(); await sleep(300) } })
a({ id: 'item-login-expiring-card', group: 'item', screen: 'item-view', state: 'card with an expiry', reach: async (c) => { await openItem(c, 'Personal', 'Amex travel') } })
a({ id: 'item-shared', group: 'item', screen: 'item-view', state: 'Shared nav entry; same picture as shared-with-me, no shared item view is opened yet', reach: async (c) => { await home(c); await nav(c.page).getByRole('button', { name: t('shell.shared') }).click(); await sleep(400) } })
a({ id: 'item-actions-menu', group: 'item', screen: 'item-view', state: 'the More menu: share / history / send / move / trash actions', reach: async (c) => { await openItem(c, 'Personal', 'Northwind Mail'); await c.page.locator('article.item button.more:visible').first().click(); await expect(c.page.getByRole('menuitem', { name: t('item.act.history'), exact: true })).toBeVisible() } })
a({ id: 'item-move', group: 'item', screen: 'item-view', state: 'move to vault', reach: async (c) => { await openItem(c, 'Personal', 'Streamflix'); await c.page.locator('article.item button.more:visible').first().click(); await c.page.getByRole('menuitem', { name: t('item.move.to'), exact: true }).click(); await sleep(400) } })
a({ id: 'item-trash-confirm', group: 'item', screen: 'item-view', state: 'move to trash confirm', reach: async (c) => { await openItem(c, 'Personal', 'Streamflix'); await c.page.locator('article.item button.more:visible').first().click(); await c.page.getByRole('menuitem', { name: 'Move to Trash', exact: true }).click(); await expect(c.page.getByRole('alertdialog')).toBeVisible() } })
a({ id: 'item-attachments', group: 'attachments', screen: 'attachments', state: 'attachment list with meter', reach: async (c) => { await openItem(c, 'Personal', 'Tenancy agreement (attachment)'); await expect(c.page.getByText(t('attachments.title')).first()).toBeVisible(); await c.page.getByText(t('attachments.title')).first().scrollIntoViewIfNeeded() } })
a({ id: 'item-attachment-delete-confirm', group: 'attachments', screen: 'attachments', state: 'delete attachment confirm', reach: async (c) => { await openItem(c, 'Personal', 'Tenancy agreement (attachment)'); await c.page.getByRole('button', { name: /^Actions for tenancy/i }).click(); await c.page.getByRole('menuitem', { name: /^Delete/ }).click(); await expect(c.page.getByRole('alertdialog')).toBeVisible() } })
a({ id: 'history-list', group: 'history', screen: 'history', state: 'versions of an edited note', reach: async (c) => { await openItem(c, 'Personal', 'Meeting notes (history)'); await sleep(1500); await c.page.locator('article.item button.more:visible').first().click(); await c.page.getByRole('menuitem', { name: t('item.act.history'), exact: true }).click(); await expect(c.page.getByText(t('history.current'))).toBeVisible() } })
a({ id: 'history-restore-confirm', group: 'history', screen: 'history', state: 'restore a version confirm', reach: async (c) => {
  await openItem(c, 'Personal', 'Meeting notes (history)'); await sleep(1500); await c.page.locator('article.item button.more:visible').first().click(); await c.page.getByRole('menuitem', { name: t('item.act.history'), exact: true }).click()
  await c.page.getByRole('button', { name: t('history.restore'), exact: true }).first().click(); await expect(c.page.getByRole('alertdialog')).toBeVisible()
} })
a({ id: 'history-trashed-item', group: 'history', screen: 'history', state: 'history of a trashed item', reach: async (c) => {
  await home(c); await navMore(c.page, 'shell.trash'); await openRow(c.page, 'Old forum')
  await c.page.locator('article.item button.more:visible').first().click(); await c.page.getByRole('menuitem', { name: t('item.act.history'), exact: true }).click().catch(() => {}); await sleep(400)
} })

// editors
const NEW: [string, string][] = [['login', 'login'], ['note', 'note'], ['card', 'card'], ['identity', 'identity'], ['password', 'password'], ['ssh', 'server (SSH)'], ['wifi', 'Wi-Fi'], ['api_credential', 'API credential'], ['passport', 'passport'], ['driver_licence', 'driver licence'], ['document', 'document'], ['custom', 'custom item']]
for (const [type, label] of NEW) a({ id: `editor-new-${type}`, group: 'editor', screen: 'item-editor', state: `new ${label}`, settle: type === 'ssh' ? 1500 : 500, reach: async (c) => { await home(c); await newItemMenu(c.page, type); await expect(c.page.getByLabel(t('editor.title'))).toBeVisible() } })
a({ id: 'editor-edit-login', group: 'editor', screen: 'item-editor', state: 'edit a login (filled, one-time code, notes, tags)', reach: async (c) => { await openItem(c, 'Personal', 'Bank of Utrecht'); await editClick(c.page); await expect(c.page.getByLabel(t('editor.title'))).toBeVisible() } })
a({ id: 'editor-save-empty-title', group: 'editor', screen: 'item-editor', state: 'saved without a title', reach: async (c) => { await home(c); await newItemMenu(c.page, 'login'); await c.page.getByRole('button', { name: tx('editor.save') }).click(); await sleep(400) } })
a({ id: 'editor-add-field', group: 'editor', screen: 'item-editor', state: 'add a field picker', reach: async (c) => { await home(c); await newItemMenu(c.page, 'custom'); await c.page.getByRole('button', { name: t('editor.field.add') }).first().click(); await expect(c.page.getByText(t('editor.add.title'))).toBeVisible() } })
a({ id: 'editor-generate-popover', group: 'editor', screen: 'item-editor', state: 'password generator popover', reach: async (c) => { await home(c); await newItemMenu(c.page, 'login'); await c.page.getByRole('button', { name: t('editor.generate') }).first().click(); await sleep(400) } })
a({ id: 'editor-delete-confirm', group: 'editor', screen: 'item-editor', state: 'Delete item from the editor: the confirm dialog', reach: async (c) => { await openItem(c, 'Personal', 'Streamflix'); await editClick(c.page); await c.page.getByRole('button', { name: t('editor.delete') }).click(); await expect(c.page.getByRole('alertdialog')).toBeVisible(); await sleep(400) } })

// generator
const generator = async (c: Ctx) => { await home(c); await c.page.keyboard.press('Control+k'); await c.page.getByPlaceholder(t('cmdk.placeholder')).fill('generator'); await c.page.keyboard.press('Enter'); await expect(c.page.getByRole('heading', { name: t('generator.title') })).toBeVisible() }
a({ id: 'generator-random', group: 'tools', screen: 'generator', state: 'random password', reach: generator })
a({ id: 'generator-passphrase', group: 'tools', screen: 'generator', state: 'passphrase', reach: async (c) => { await generator(c); await c.page.getByRole('button', { name: t('generator.tab.passphrase'), exact: true }).click() } })
a({ id: 'generator-pin', group: 'tools', screen: 'generator', state: 'PIN', reach: async (c) => { await generator(c); await c.page.getByRole('button', { name: t('generator.tab.pin'), exact: true }).click() } })

// tools
a({ id: 'shared-with-me', group: 'social', screen: 'shared-with-me', state: 'vaults, items and invites shared by B', reach: async (c) => { await home(c); await openTool(c.page, 'shell.shared'); await expect(c.page.getByText(t('share.shared.sub'))).toBeVisible() } })
a({ id: 'share-item', group: 'social', screen: 'share', state: 'share an item (form + people with access)', reach: async (c) => { await openItem(c, 'Personal', 'Northwind Mail'); await c.page.getByRole('button', { name: t('item.act.share'), exact: true }).click(); await sleep(800) } })
a({ id: 'share-vault', group: 'social', screen: 'share', state: 'share a whole vault', reach: async (c) => { await openItem(c, 'Personal', 'Northwind Mail'); await c.page.getByRole('button', { name: t('item.act.share'), exact: true }).click(); await c.page.getByLabel(t('share.scope.vault')).check().catch(async () => { await c.page.getByText(t('share.scope.vault')).first().click() }); await sleep(600) } })
a({ id: 'send-list', group: 'social', screen: 'send', state: 'Send links list', reach: async (c) => { await home(c); await openTool(c.page, 'shell.send'); await expect(c.page.getByRole('heading', { name: t('send.title') })).toBeVisible() } })
a({ id: 'send-form', group: 'social', screen: 'send', state: 'new Send link form', reach: async (c) => { await home(c); await openTool(c.page, 'shell.send'); await c.page.getByRole('button', { name: t('send.new') }).click(); await sleep(500) } })
a({ id: 'send-ready', group: 'social', screen: 'send', state: 'link created (ready to copy)', reach: async (c) => { await home(c); await openTool(c.page, 'shell.send'); await c.page.getByRole('button', { name: t('send.new') }).click(); await c.page.getByRole('button', { name: t('send.form.create') }).click(); await expect(c.page.getByText(/Link created/)).toBeVisible({ timeout: 30000 }) } })
a({ id: 'send-list-finished', group: 'social', screen: 'send', state: 'Send links list scrolled to the finished (used up) group', reach: async (c) => {
  await home(c); await openTool(c.page, 'shell.send'); await expect(c.page.getByText(t('send.finished'), { exact: true }).first()).toBeVisible({ timeout: 20000 })
  await c.page.getByText(t('send.finished'), { exact: true }).first().scrollIntoViewIfNeeded(); await sleep(400)
} })
a({ id: 'emergency', group: 'social', screen: 'emergency-access', state: 'trusted contact (B) active', reach: async (c) => { await home(c); await openTool(c.page, 'shell.emergency'); await expect(c.page.getByRole('heading', { name: t('emergency.title') })).toBeVisible(); await sleep(600) } })
a({ id: 'emergency-add', group: 'social', screen: 'emergency-access', state: 'add a trusted contact form', reach: async (c) => { await home(c); await openTool(c.page, 'shell.emergency'); await c.page.getByRole('button', { name: t('emergency.add') }).click(); await expect(c.page.getByLabel(t('emergency.email'))).toBeVisible() } })
const grantee = (c: Ctx) => c.seed.accounts.find((x) => x.id === 'E')?.email ?? c.A.email.replace(/^pf-a/, 'pf-e') // the contact whose access request the seed leaves waiting
a({ id: 'emergency-requested', group: 'social', screen: 'emergency-access', state: 'a trusted contact has asked for access (grantor view: wait, deny, allow now)', reach: async (c) => {
  await home(c); await openTool(c.page, 'shell.emergency'); await c.page.getByRole('button', { name: grantee(c) }).first().click()
  await expect(c.page.getByRole('button', { name: t('emergency.deny') })).toBeVisible({ timeout: 20000 }); await sleep(500)
} })
// ---- sharing and emergency compare (pf-215). Account C is the other side; it signs in once in a second browser (c.mem.cPage).
const openShare = async (c: Ctx) => {
  await openItem(c, 'Personal', 'Northwind Mail'); await c.page.getByRole('button', { name: t('item.act.share'), exact: true }).click()
  await expect(c.page.getByLabel(t('share.email'))).toBeVisible()
}
const shareClick = (p: Page) => p.getByRole('button', { name: tx('share.send') }).click()
/** The key-changed picture: while armed, the server's key for every address reads as another valid key (the curve base point), so a pinned contact looks rekeyed. */
const armKeyChange = async (c: Ctx) => {
  c.mem.kcUntil = Date.now() + 60_000
  if (c.mem.kcRoute) return
  c.mem.kcRoute = true
  await c.ctx.route('**/auth/public-key/**', async (r) => {
    if (Date.now() > ((c.mem.kcUntil as number) ?? 0)) return r.fallback()
    await r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ public_key: 'CQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=' }) })
  })
}
const disarmKeyChange = (c: Ctx) => { c.mem.kcUntil = 0 }
/** C in its own browser, signed in and unlocked, past the first-vault step. */
const cPage = async (c: Ctx): Promise<Page> => {
  if (c.mem.cPage) return c.mem.cPage as Page
  const ctx = await c.browser.newContext({ baseURL: c.seed.web, viewport: VIEWPORTS.desktop }); otherDevices.push(ctx)
  const p = await ctx.newPage(); c.mem.cPage = p
  try {
    await p.goto('/'); await p.getByRole('button', { name: t('auth.welcome.signin') }).click()
    await p.getByLabel(t('auth.field.email')).fill(c.C.email); await p.getByLabel(tx('auth.field.password')).fill(c.C.password); await submitSignin(p)
    for (let i = 0; i < 12; i++) await p.getByLabel(t('auth.phrase.word', { n: i + 1 }), { exact: true }).fill(c.C.phrase![i]!)
    await p.getByRole('button', { name: t('auth.phrase.submit') }).click()
    await p.getByLabel(t('vaults.none.name')).or(nav(p)).first().waitFor({ timeout: 60000 })
    if (!(await nav(p).isVisible().catch(() => false))) await createFirstVault(p, 'Mine')
  } finally { /* nothing to release */ }
  return p
}
/** This browser has pinned nobody yet (the seed pinned B in another one): share one item to B once, ticking the safety-number compare. */
const pinB = async (c: Ctx) => {
  if (c.mem.bPinned) return
  await openShare(c); await c.page.getByLabel(t('share.email')).fill(c.B.email); await shareClick(c.page)
  await c.page.getByLabel(t('share.card.match')).check(); await shareClick(c.page)
  await expect(c.page.getByText(t('share.waiting', { email: c.B.email }))).toBeVisible({ timeout: 30000 }); c.mem.bPinned = true
  await c.page.getByRole('button', { name: t('share.close'), exact: true }).click()
}
a({ id: 'share-found', group: 'social', screen: 'share', state: 'address of a known contact typed: the Found pill', reach: async (c) => { disarmKeyChange(c); await pinB(c); await openShare(c); await c.page.getByLabel(t('share.email')).fill(c.B.email); await sleep(1500) /* the Found pill is gone from the dialog (the address is just typed) */ } })
a({ id: 'share-notfound', group: 'social', screen: 'share', state: 'address with no Beebeeb account: nothing is shared', reach: async (c) => { disarmKeyChange(c); await openShare(c); await c.page.getByLabel(t('share.email')).fill('nobody-' + rnd() + '@example.com'); await shareClick(c.page); await expect(c.page.getByText(t('share.err.unknownRecipient'))).toBeVisible({ timeout: 30000 }) } })
/** A throwaway account in its own browser, signed up with a vault. The Family invite flows use one per state: an earlier run
 *  (or an earlier wave) leaves C approved or finished on the shared stack, and an invite cannot be taken back, so a reused C
 *  would never show "Invited" or "Accepted" again. */
type Who = { email: string; password: string; page: Page }
const fresh = async (c: Ctx, key: string): Promise<Who> => {
  if (c.mem[key]) return c.mem[key] as Who
  const ctx = await c.browser.newContext({ baseURL: c.seed.web, viewport: VIEWPORTS.desktop }); otherDevices.push(ctx)
  const page = await ctx.newPage(); const acct = await signUpWithVault(page)
  return (c.mem[key] = { email: acct.email, password: acct.password, page }) as Who
}
/** A invites `w` to the whole Family vault (once); leaves the share dialog of that vault open on A. */
const invite = async (c: Ctx, w: Who) => {
  await home(c, 'Family'); await openRow(c.page, 'Family photos')
  await c.page.getByRole('button', { name: t('item.act.share'), exact: true }).click()
  await c.page.getByRole('button', { name: t('share.scope.vault'), exact: true }).click()
  await expect(c.page.getByText(t('share.people'), { exact: true })).toBeVisible({ timeout: 30000 }) // the people list has loaded
  if (!c.mem['invited-' + w.email]) {
    await c.page.getByLabel(t('share.email')).fill(w.email); await shareClick(c.page)
    await expect(c.page.getByText(t('share.sentVault', { email: w.email }))).toBeVisible({ timeout: 30000 }); c.mem['invited-' + w.email] = true
  }
}
const accept = async (c: Ctx, w: Who) => {
  if (c.mem['accepted-' + w.email]) return
  await openTool(w.page, 'shell.shared'); await w.page.getByRole('button', { name: t('share.accept'), exact: true }).first().click({ timeout: 30000 }); c.mem['accepted-' + w.email] = true
}
const reopen = async (c: Ctx, w: Who) => { await c.page.reload(); await unlockWithPassword(c.page, c.A.password); await invite(c, w) }
a({ id: 'share-pending', group: 'social', screen: 'share', state: 'whole vault invite sent, not accepted yet', reach: async (c) => { disarmKeyChange(c); await invite(c, await fresh(c, 'whoPending')); await expect(c.page.getByText(t('share.pending.invited')).first()).toBeVisible({ timeout: 20000 }) } })
a({ id: 'share-accepted', group: 'social', screen: 'share', state: 'the invite was accepted: waiting for the owner to approve', reach: async (c) => {
  disarmKeyChange(c); const w = await fresh(c, 'whoAccepted'); await invite(c, w); await accept(c, w); await reopen(c, w)
  await expect(c.page.getByText(t('share.pending.accepted')).first()).toBeVisible({ timeout: 30000 })
} })
a({ id: 'share-revoke', group: 'social', screen: 'share', state: 'approve a new member, they finish, then Revoke: the password dialog', reach: async (c) => {
  disarmKeyChange(c); const w = await fresh(c, 'whoRevoke'); await invite(c, w); await accept(c, w); await reopen(c, w)
  // A pending row does not show the invitee's address, so approve every accepted invite (leftovers of earlier runs included)
  const accepted = c.page.locator('.shr-pend').filter({ has: c.page.getByRole('button', { name: t('share.approve') }) })
  for (let i = 0; i < 12 && (await accepted.count()) > 0; i++) {
    const row = accepted.first(); await row.getByRole('button', { name: t('share.approve') }).click(); await row.getByLabel(t('share.card.match')).check(); await row.getByRole('button', { name: t('share.approve') }).click()
    await expect(c.page.getByText(t('share.approved')).first()).toBeVisible({ timeout: 30000 }); await expect(accepted).toHaveCount((await accepted.count()) - 1, { timeout: 30000 }).catch(() => {})
  }
  // the new member's Shared with me finishes the approved invite; only then is it a member A can revoke
  const fam = w.page.getByRole('button', { name: /^Family/ }).first()
  for (let i = 0; i < 5 && !(await fam.isVisible().catch(() => false)); i++) { await w.page.reload(); await unlockWithPassword(w.page, w.password); await openTool(w.page, 'shell.shared'); await fam.waitFor({ timeout: 8000 }).catch(() => {}) }
  await fam.click({ timeout: 10000 })
  await reopen(c, w)
  await c.page.locator('.shr-member').getByRole('button', { name: t('share.revoke') }).last().click() // members show as Unknown member, no address; await expect(c.page.getByLabel(t('share.revoke.password'))).toBeVisible()
} })
a({ id: 'share-key-changed', group: 'social', screen: 'share', state: 'a pinned contact\'s key changed: both numbers, nothing shared', reach: async (c) => {
  disarmKeyChange(c); await pinB(c); await armKeyChange(c); await openShare(c); await c.page.getByLabel(t('share.email')).fill(c.B.email); await shareClick(c.page)
  await expect(c.page.getByText(t('share.changed.title', { who: c.B.email }))).toBeVisible({ timeout: 30000 }); disarmKeyChange(c)
} })
/** C (never compared by A) shares one item to A: A's Shared with me lists it as Unverified. */
const cSharesToA = async (c: Ctx) => {
  if (c.mem.cShared) return
  const p = await cPage(c); const title = 'From C ' + rnd()
  await createItem(p, 'shell.new.login', title, [[/^password/i, 'pw-' + rnd()]])
  await openItemE(p, title); await p.getByRole('button', { name: t('item.act.share'), exact: true }).click()
  await p.getByLabel(t('share.email')).fill(c.A.email); await shareClick(p)
  await p.getByLabel(t('share.card.match')).check(); await shareClick(p)
  await expect(p.getByText(t('share.waiting', { email: c.A.email }))).toBeVisible({ timeout: 30000 }); c.mem.cShared = true
  await p.getByRole('button', { name: t('share.close'), exact: true }).click().catch(() => {}); await p.keyboard.press('Escape')
}
a({ id: 'shared-with-me-unverified', group: 'social', screen: 'shared-with-me', state: 'a shared item whose sender this device has not compared yet: Unverified + Compare', reach: async (c) => { disarmKeyChange(c); await cSharesToA(c); await c.page.reload(); await unlockWithPassword(c.page, c.A.password); await home(c); await openTool(c.page, 'shell.shared'); await expect(c.page.getByText(t('share.unverified')).first()).toBeVisible({ timeout: 30000 }) } })
a({ id: 'emergency-compare-grantor', group: 'social', screen: 'emergency-access', state: 'grantor: contact C accepted, the safety number to compare before Confirm', reach: async (c) => {
  disarmKeyChange(c); await home(c); await openTool(c.page, 'shell.emergency')
  if (!c.mem.eInvited) {
    await c.page.getByRole('button', { name: t('emergency.add') }).click(); await c.page.getByLabel(t('emergency.email')).fill(c.C.email); await c.page.getByRole('button', { name: tx('emergency.waitOpt', { n: 7 }), exact: true }).click()
    await c.page.getByRole('button', { name: t('emergency.invite') }).click(); await expect(c.page.getByText(t('emergency.invited'))).toBeVisible({ timeout: 30000 }); c.mem.eInvited = true
  }
  if (!c.mem.eAccepted) { // a rerun finds C's acceptance already on the account: nothing left to accept
    const p = await cPage(c); await p.keyboard.press('Escape'); await openTool(p, 'shell.emergency'); const ac = p.getByRole('button', { name: t('emergency.accept'), exact: true }).first()
    if (await ac.waitFor({ timeout: 10000 }).then(() => true, () => false)) { await ac.click(); await expect(p.getByText(t('emergency.accepted'))).toBeVisible() }
    c.mem.eAccepted = true
  }
  await c.page.reload(); await unlockWithPassword(c.page, c.A.password); await openTool(c.page, 'shell.emergency')
  await c.page.getByRole('button', { name: c.C.email }).first().click(); await expect(c.page.locator('.shr-groups').first()).toBeVisible({ timeout: 30000 })
} })
a({ id: 'emergency-compare-grantee', group: 'social', screen: 'emergency-access', state: 'grantee: C invited A and A accepted, the number to read out', reach: async (c) => {
  disarmKeyChange(c); const p = await cPage(c); await p.keyboard.press('Escape'); await openTool(p, 'shell.emergency')
  if (!c.mem.gInvited) {
    await p.getByRole('button', { name: t('emergency.add') }).click(); await p.getByLabel(t('emergency.email')).fill(c.A.email); await p.getByRole('button', { name: tx('emergency.waitOpt', { n: 7 }), exact: true }).click()
    await p.getByRole('button', { name: t('emergency.invite') }).click(); await expect(p.getByText(t('emergency.invited'))).toBeVisible({ timeout: 30000 }); c.mem.gInvited = true
  }
  await c.page.reload(); await unlockWithPassword(c.page, c.A.password); await openTool(c.page, 'shell.emergency')
  const ac = c.page.getByRole('button', { name: t('emergency.accept'), exact: true }).first() // already accepted on a rerun
  if (await ac.waitFor({ timeout: 10000 }).then(() => true, () => false)) { await ac.click(); await expect(c.page.getByText(t('emergency.accepted'))).toBeVisible() }
  await c.page.getByRole('button', { name: c.C.email }).first().click(); await expect(c.page.locator('.shr-groups').first()).toBeVisible({ timeout: 30000 })
} })
const travelToggle = (c: Ctx) => c.page.getByRole('switch', { name: t('travel.toggle.label'), exact: true })
const travelSafe = (c: Ctx) => c.page.getByRole('switch', { name: t('travel.safe.toggle', { name: 'Personal' }) })
/** The main switch stays disabled until one vault is marked safe. */
const travelArm = async (c: Ctx) => { if (!(await travelSafe(c).isChecked())) { await travelSafe(c).click(); await expect(travelToggle(c)).toBeEnabled({ timeout: 15000 }); await sleep(1000) } }
/** Every travel state starts from travel mode off (a run that stopped halfway leaves it on): turn it off with the password. */
const travelReset = async (c: Ctx) => {
  await home(c); await openTool(c.page, 'shell.travel'); await sleep(800)
  if (await c.page.getByText(t('travel.on.title')).isVisible().catch(() => false)) {
    await travelToggle(c).click(); await c.page.locator('input[type=password]').last().fill(c.A.password); await c.page.getByRole('button', { name: t('travel.confirm.go') }).click()
    await expect(c.page.getByText(t('travel.off.title'))).toBeVisible({ timeout: 60000 })
  }
}
a({ id: 'travel-off', group: 'social', screen: 'travel-mode', state: 'off, vaults marked safe', reach: async (c) => { await travelReset(c); await expect(c.page.getByText(t('travel.off.title'))).toBeVisible() } })
a({ id: 'travel-on', group: 'social', screen: 'travel-mode', state: 'on (turned back off after the shot by the next reset)', reach: async (c) => {
  await travelReset(c); await travelArm(c)
  await travelToggle(c).click(); await sleep(3000) // turning it on drops the hidden vaults and locks Pass
  if (await c.page.getByLabel(tx('lockscreen.password')).isVisible().catch(() => false)) {
    await unlockWithPassword(c.page, c.A.password); await sleep(800); await c.page.getByRole('button', { name: t('lockscreen.notNow'), exact: true }).first().click({ timeout: 1500 }).catch(() => {}); await openTool(c.page, 'shell.travel')
  }
  await expect(c.page.getByText(t('travel.on.title'))).toBeVisible({ timeout: 30000 }); c.mem.travelOn = true
} })
a({ id: 'travel-off-confirm', group: 'social', screen: 'travel-mode', state: 'turn off needs the password', reach: async (c) => {
  await travelReset(c); await travelArm(c); await travelToggle(c).click(); await sleep(3000) // turning it on locks Pass: unlock, back to the tool
  if (await c.page.getByLabel(tx('lockscreen.password')).isVisible().catch(() => false)) { await unlockWithPassword(c.page, c.A.password); await sleep(800); await dismissOffer(c.page); await openTool(c.page, 'shell.travel') }
  await expect(c.page.getByText(t('travel.on.title'))).toBeVisible({ timeout: 30000 })
  await travelToggle(c).click(); await expect(c.page.locator('input[type=password]').last()).toBeVisible()
} })
a({ id: 'travel-off-wrong', chain: true, group: 'social', screen: 'travel-mode', state: 'wrong password, still on', reach: async (c) => {
  await c.page.locator('input[type=password]').last().fill('not the password'); await c.page.getByRole('button', { name: t('travel.confirm.go') }).click(); await expect(c.page.getByText(t('travel.confirm.wrong'))).toBeVisible({ timeout: 30000 })
} })
a({ id: 'travel-restore', chain: true, group: 'social', screen: 'travel-mode', state: 'turned off again (cleanup, shot is the off state after a round trip)', reach: async (c) => {
  await c.page.locator('input[type=password]').last().fill(c.A.password); await c.page.getByRole('button', { name: t('travel.confirm.go') }).click(); await expect(c.page.getByText(t('travel.off.title'))).toBeVisible({ timeout: 60000 }); c.mem.travelOn = false
  if (await travelSafe(c).isChecked().catch(() => false)) { await travelSafe(c).click(); await sleep(800) } // leave the seed as found, so travel-off looks the same next run
} })
a({ id: 'health-overview', group: 'tools', screen: 'password-health', state: 'before the first check', reach: async (c) => { await home(c); await openTool(c.page, 'shell.health'); await expect(c.page.getByRole('heading', { name: t('health.title') })).toBeVisible() } })
/** The checks run on this device when the page opens; "Check again" reruns them, "Check for breaches" asks the breach list (rate limited). */
const runHealth = async (c: Ctx) => { await c.page.getByRole('button', { name: 'Check again', exact: true }).click(); await sleep(1500) }
a({ id: 'health-checked', group: 'tools', screen: 'password-health', state: 'after the check (score, groups)', reach: async (c) => { await home(c); await openTool(c.page, 'shell.health'); await runHealth(c); await sleep(800) } })
for (const [id, text] of [['reused', 'Same password on several sites'], ['weak', 'Short or easy to guess'], ['old', 'Not changed for 2 years'], ['http', 'Old CMS'], ['breached', 'found in breaches']] as const)
  a({ id: `health-${id}`, group: 'tools', screen: 'password-health', state: `${id} group detail`, reach: async (c) => {
    await home(c); await openTool(c.page, 'shell.health'); await expect(c.page.getByText(text).first()).toBeVisible({ timeout: 20000 })
    if (id === 'breached') await c.page.getByText(text).first().scrollIntoViewIfNeeded(); else await c.page.getByText(text).first().click(); await sleep(600)
  } })
a({ id: 'import-source', group: 'tools', screen: 'import', state: 'choose a source', reach: async (c) => { await home(c); await openTool(c.page, 'shell.importExport'); await sleep(500) } })
a({ id: 'import-file', group: 'tools', screen: 'import', state: 'choose the export file', reach: async (c) => { await home(c); await openTool(c.page, 'shell.importExport'); await c.page.getByRole('button', { name: /Beebeeb Pass/ }).first().click(); await expect(c.page.getByText(t('import.file.drop'))).toBeVisible() } })
a({ id: 'import-wrong-format', group: 'tools', screen: 'import', state: 'file does not match the source', reach: async (c) => {
  await home(c); await openTool(c.page, 'shell.importExport'); await c.page.getByRole('button', { name: /^1Password/i }).click()
  await c.page.locator('input[type=file]').setInputFiles({ name: 'x.csv', mimeType: 'text/csv', buffer: Buffer.from('a,b\n1,2\n') }); await sleep(1500)
} })
a({ id: 'import-password', group: 'tools', screen: 'import', state: 'password-protected file', reach: async (c) => {
  await home(c); await openTool(c.page, 'shell.importExport'); await c.page.getByRole('button', { name: /Beebeeb Pass/ }).first().click()
  await c.page.locator('input[type=file]').setInputFiles(`${(await import('./lib.ts')).STATE_DIR}/seed-files/seed-Family.zip`); await expect(c.page.getByText(t('import.password.title'))).toBeVisible({ timeout: 20000 })
} })
a({ id: 'import-preview', chain: true, group: 'tools', screen: 'import', state: 'preview, ready to import (not committed)', reach: async (c) => {
  await c.page.getByLabel(t('import.password.label')).fill('seed-file-password-dev'); await c.page.getByRole('button', { name: t('import.password.open') }).click(); await expect(c.page.getByText(t('import.preview.title'))).toBeVisible({ timeout: 60000 })
} })
a({ id: 'export-form', group: 'tools', screen: 'export', state: 'encrypted Pass file form', reach: async (c) => { await home(c); await c.page.keyboard.press('Control+k'); await c.page.getByPlaceholder(t('cmdk.placeholder')).fill(t('cmdk.tool.export')); await c.page.keyboard.press('Enter'); await expect(c.page.getByText(t('export.format.csv')).first()).toBeVisible() } })
a({ id: 'export-csv', chain: true, group: 'tools', screen: 'export', state: 'CSV, unencrypted warning', reach: async (c) => { await c.page.getByText(t('export.format.csv')).first().click(); await expect(c.page.getByText(t('export.csv.title'))).toBeVisible() } })
a({ id: 'export-error', chain: true, group: 'tools', screen: 'export', state: 'validation error (no account password)', reach: async (c) => { await c.page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click(); await sleep(500) } })
a({ id: 'export-done', group: 'tools', screen: 'export', state: 'encrypted export finished (strong file password)', reach: async (c) => {
  await home(c); await c.page.keyboard.press('Control+k'); await c.page.getByPlaceholder(t('cmdk.placeholder')).fill(t('cmdk.tool.export')); await c.page.keyboard.press('Enter'); await expect(c.page.getByText(t('export.format.csv')).first()).toBeVisible()
  await c.page.getByRole('button', { name: t('export.gen.own') }).click()
  await c.page.getByLabel(t('export.filepw'), { exact: true }).fill('Correct-Horse-Battery-Staple-42!'); await c.page.getByLabel(t('export.account'), { exact: true }).fill(c.A.password)
  await c.page.getByRole('button', { name: /^Export( \d+ items)?$/ }).click(); await expect(c.page.getByText(new RegExp(t('export.done', { n: '@@' }).split('@@')[0]!))).toBeVisible({ timeout: 90000 })
} })

// settings and account
const settings = async (c: Ctx, section?: string) => { await home(c); await gotoSettings(c.page, section) }
// the seven panes of the settings rail (settings.ts RAIL; task 35): the old section ids map onto them
for (const [id, pane] of [['general', 'appearance'], ['autolock', 'autolock'], ['autofill', 'autofill'], ['data', 'data'], ['desktop', 'desktop']] as const)
  a({ id: `settings-${id}`, group: 'settings', screen: 'settings', state: `${id} tab`, reach: async (c) => { await settings(c, t(`set2.nav.${pane}`)); await sleep(500) } })
a({ id: 'settings-pin-form', group: 'settings', screen: 'settings', state: 'auto-lock tab, setting a PIN', reach: async (c) => { await settings(c, t('settings.nav.autolock')); await c.page.getByRole('button', { name: t('settings.pin.set') }).click(); await expect(c.page.getByLabel(t('settings.pin.new'))).toBeVisible() } })
/** Account pane -> its Devices and sessions row -> the Security tab (devices, activity, sign out, delete are reached from there). */
const toSecurity = async (c: Ctx) => { await settings(c, t('settings.nav.account')); await c.page.getByRole('button', { name: 'Devices and sessions' }).click(); await sleep(500) }
const accountReach: Record<string, (c: Ctx) => Promise<void>> = {
  account: async (c) => { await settings(c, t('settings.nav.account')) },
  security: toSecurity,
  devices: async (c) => { await toSecurity(c); await c.page.getByRole('button', { name: 'Devices and sessions' }).click() },
  activity: async (c) => { await toSecurity(c); await c.page.getByRole('button', { name: t('account.activity.title') }).click() },
  delete: async (c) => { await toSecurity(c); await c.page.getByRole('button', { name: t('account.delete.title') }).click() },
}
for (const id of Object.keys(accountReach))
  a({ id: `account-${id}`, group: 'account', screen: 'account', state: `${id} tab`, reach: async (c) => { await accountReach[id]!(c); await sleep(900) } })
a({ id: 'account-change-password', group: 'account', screen: 'account', state: 'change password panel (task 52; frame 38)', reach: async (c) => { await settings(c, t('settings.nav.account')); await c.page.getByRole('button', { name: /^Change password/ }).click(); await sleep(900) } })
a({ id: 'account-devices-signout-confirm', group: 'account', screen: 'account', state: 'sign out a device, destructive confirm', reach: async (c) => {
  await accountReach.devices!(c); await c.page.getByRole('button', { name: t('account.devices.others') }).click(); await expect(c.page.getByRole('alertdialog')).toBeVisible()
} })
a({ id: 'account-devices-signout-one-confirm', group: 'account', screen: 'account', state: 'sign out one other device, destructive confirm', reach: async (c) => {
  await accountReach.devices!(c); await c.page.getByRole('button', { name: t('account.devices.signOut'), exact: true }).first().click(); await expect(c.page.getByRole('alertdialog')).toBeVisible()
} })
a({ id: 'account-delete-type', group: 'account', screen: 'account', state: 'delete account, type DELETE step (typed so far, box unchecked)', reach: async (c) => {
  await accountReach.delete!(c)
  await c.page.getByRole('button', { name: t('account.delete.continue') }).click(); await expect(c.page.getByRole('heading', { name: t('account.delete.typeTitle') })).toBeVisible()
  await c.page.getByLabel(t('account.delete.typeLabel')).fill(t('account.delete.word').slice(0, -1)); await sleep(300)
} })
a({ id: 'account-devices-signout-all-confirm', group: 'account', screen: 'account', state: 'sign out of all apps, destructive confirm', reach: async (c) => {
  await toSecurity(c); await c.page.getByRole('button', { name: t('account.security.signoutAll') }).click(); await expect(c.page.getByRole('alertdialog')).toBeVisible()
} })
a({ id: 'account-devices-signout-this-confirm', group: 'account', screen: 'account', state: 'sign out of this app, destructive confirm', reach: async (c) => {
  await toSecurity(c); await c.page.getByRole('button', { name: t('account.security.signoutPass') }).click(); await expect(c.page.getByRole('alertdialog')).toBeVisible()
} })
a({ id: 'approve-code', group: 'account', screen: 'approve-a-sign-in', state: 'type the code from the other device', reach: async (c) => { await home(c); await c.page.getByRole('button', { name: t('shell.account.menu') }).click(); await c.page.getByRole('menuitem', { name: t('shell.menu.approve') }).click(); await expect(c.page.getByRole('dialog').getByText(t('approve.title')).first()).toBeVisible() } })
a({ id: 'approve-no-match', chain: true, group: 'account', screen: 'approve-a-sign-in', state: 'no request matches that code', reach: async (c) => { await c.page.getByLabel(t('approve.codeLabel')).first().fill('ABCD2345'); await c.page.getByRole('button', { name: t('approve.continue') }).click(); await expect(c.page.getByText(t('approve.noMatch'))).toBeVisible({ timeout: 20000 }) } })
// A second browser stands in for the other device: it signs in with A's password, reaches the phrase screen and asks for approval.
let otherDevices: BrowserContext[] = []
let otherPage: any
const otherDeviceAsks = async (c: Ctx) => {
  await Promise.all(otherDevices.map((x) => x.close().catch(() => {}))); otherDevices = []
  const ctx = await c.browser.newContext({ baseURL: c.seed.web, viewport: VIEWPORTS.desktop }); otherDevices.push(ctx)
  const p = await ctx.newPage(); otherPage = p; await toPhrase({ ...c, page: p }); await p.getByRole('button', { name: t('auth.phrase.approve') }).click(); await expect(p.getByText(t('link.waiting')).first()).toBeVisible({ timeout: 30000 })
}
const approveReview = async (c: Ctx) => {
  await otherDeviceAsks(c); await home(c); await c.page.getByRole('button', { name: t('shell.account.menu') }).click(); await c.page.getByRole('menuitem', { name: t('shell.menu.approve') }).click()
  const code = (await otherPage.getByLabel(t('link.code')).first().textContent()) ?? ''; await c.page.getByLabel(t('approve.codeLabel')).first().fill(code.trim()); await c.page.getByRole('button', { name: t('approve.continue') }).click()
  // Stale pending requests of earlier states may be waiting too: the API gives no code back, so a picker can show; choose the newest row.
  const review = c.page.getByRole('button', { name: t('approve.approve') })
  await expect(review.or(c.page.getByText(t('approve.pickSub')))).toBeVisible({ timeout: 20000 })
  if (!(await review.isVisible())) {
    const rows = c.page.locator('.approve-pick'); const at = await rows.evaluateAll((els) => els.map((e) => (e.querySelector('.sub')?.textContent ?? '').replace(/^\D*/, '')))
    const secs = at.map((x) => { const m = /(\d+):(\d+):(\d+)\s*([AP]M)?/i.exec(x); return m ? ((Number(m[1]) % 12) + (/P/i.test(m[4] ?? '') ? 12 : 0)) * 3600 + Number(m[2]) * 60 + Number(m[3]) : 0 })
    await rows.nth(secs.indexOf(Math.max(...secs))).click()
  }
  await expect(review).toBeVisible({ timeout: 20000 })
}
a({ id: 'approve-review', group: 'account', screen: 'approve-a-sign-in', state: 'review the request from another device (name, time, code, approve / deny)', reach: approveReview })
a({ id: 'approve-approved', group: 'account', screen: 'approve-a-sign-in', state: 'approved', reach: async (c) => { await approveReview(c); await c.page.getByRole('button', { name: t('approve.approve') }).click(); await expect(c.page.getByText(t('approve.doneTitle'))).toBeVisible({ timeout: 60000 }) } })
a({ id: 'approve-denied', group: 'account', screen: 'approve-a-sign-in', state: 'denied', reach: async (c) => { await approveReview(c); await c.page.getByRole('button', { name: t('approve.deny') }).click(); await expect(c.page.getByText(t('approve.deniedTitle'))).toBeVisible({ timeout: 60000 }) } })

// ---------------------------------------------------------------------------------------------------------------- system states
a({ id: 'system-offline', group: 'system', screen: 'shell', state: 'offline banner (read-only, last synced)', reach: async (c) => { await home(c); await c.ctx.setOffline(true); await c.page.evaluate(() => dispatchEvent(new Event('offline'))); await expect(c.page.getByText(t('shell.offline.title')).first()).toBeVisible({ timeout: 15000 }); c.mem.offline = true } })
a({ id: 'system-online-again', chain: true, group: 'system', screen: 'shell', state: 'back online (banner gone), cleanup', reach: async (c) => { await c.ctx.setOffline(false); await c.page.evaluate(() => dispatchEvent(new Event('online'))); await sleep(800); c.mem.offline = false } })
a({ id: 'system-sync-error', group: 'system', screen: 'shell', state: 'could not sync', reach: async (c) => {
  await home(c); await c.ctx.route('**/api/v1/pass/**', (r) => r.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' }))
  await c.page.keyboard.press('Control+k'); await c.page.keyboard.press('Escape'); await selectVault(c.page, 'Work'); await sleep(1500)
  await c.ctx.unroute('**/api/v1/pass/**')
} })
a({ id: 'toast-saved', group: 'system', settle: 0, screen: 'shell', state: 'toast after an action (copy password)', reach: async (c) => {
  await c.ctx.grantPermissions(['clipboard-read', 'clipboard-write']).catch(() => {}); await openItem(c, 'Personal', 'Northwind Mail'); await c.page.getByRole('button', { name: /^Copy/ }).first().click()
} })

// lock screens (account A, signed in; each state locks and the next reset unlocks)
const lock = async (c: Ctx) => { await home(c); await lockNow(c.page) }
a({ id: 'lock-password', group: 'lock', screen: 'lock', state: 'locked, password', frame: 'PI-02', reach: lock })
a({ id: 'lock-wrong-password', chain: true, group: 'lock', screen: 'lock', state: 'wrong password', reach: async (c) => { await c.page.getByLabel(tx('lockscreen.password')).fill('definitely wrong'); await c.page.getByRole('button', { name: tx('lockscreen.unlock') }).click(); await expect(c.page.getByText(t('lockscreen.wrongPassword'))).toBeVisible({ timeout: 30000 }) } })
a({ id: 'lock-offline', chain: true, group: 'lock', screen: 'lock', state: 'unlocked while offline: the shell with the offline, read-only banner (unlock needs no network)', reach: async (c) => { await c.ctx.setOffline(true); await c.page.getByLabel(tx('lockscreen.password')).fill(c.A.password); await c.page.getByRole('button', { name: tx('lockscreen.unlock') }).click(); await sleep(1500) } })
a({ id: 'lock-unlocking', group: 'lock', screen: 'lock', state: 'unlocking (working)', reach: async (c) => {
  await lock(c); await c.page.getByLabel(tx('lockscreen.password')).fill(c.A.password)
  await c.ctx.route('**/api/v1/**', async (r) => { await sleep(15000); await r.continue() }); await c.page.getByRole('button', { name: tx('lockscreen.unlock') }).click(); await expect(c.page.getByText(t('lockscreen.unlocking'))).toBeVisible({ timeout: 10000 })
} })
a({ id: 'lock-sign-out-confirm-path', chain: true, group: 'lock', screen: 'lock', state: 'lock screen after a reload; same picture as lock-password', reach: async (c) => { await c.ctx.unrouteAll({ behavior: 'ignoreErrors' }); await c.page.reload(); await expect(c.page.getByRole('button', { name: t('lockscreen.signOut') })).toBeVisible() } })
// "Not now" snoozes the offer for 30 days in the account's settings, and the harness dismisses it at every sign-in, so the shared
// account A never shows it again: this state uses a fresh account of its own (anon session = fresh browser, closed after).
add({ id: 'lock-offer', group: 'lock', screen: 'lock', state: 'after a password unlock: the "Unlock faster" offer card above the list (PM-01d)', session: 'anon', reach: async (c) => {
  const acct = await signUpWithVault(c.page)
  await createItem(c.page, 'shell.new.login', 'Example login', [[/^password/i, 'pw-' + rnd()]]) // the card sits in the item list, not in the empty-vault screen
  await c.page.reload() // the app offers once per page load, so a reload (it locks) is the way to the first password unlock
  await expect(c.page.getByRole('heading', { name: LOCKED })).toBeVisible(); await unlockWithPassword(c.page, acct.password); await expect(c.page.locator('aside.lock-offer-banner')).toBeVisible({ timeout: 15000 }); await sleep(400)
} })
/** Settings fill the window and have no account menu: go back to Pass first. */
const lockFromSettings = async (c: Ctx) => { const dismiss = c.page.getByRole('button', { name: t('shell.emergencyDismiss') }); if (await dismiss.isVisible().catch(() => false)) await dismiss.click(); const back = c.page.getByRole('button', { name: t('settings.back') }); if (await back.isVisible().catch(() => false)) await back.click(); await lockNow(c.page) }
const withPin = async (c: Ctx) => {
  if (!c.mem.pin) {
    await unlockIfLocked(c); await gotoSettings(c.page, t('settings.nav.autolock')); await c.page.getByRole('button', { name: t('settings.pin.set') }).click()
    await c.page.getByLabel(t('settings.pin.new')).fill('482913'); await c.page.getByLabel(t('settings.pin.again')).fill('482913'); await c.page.getByRole('button', { name: t('settings.pin.save') }).click()
    await expect(c.page.getByRole('button', { name: t('settings.pin.remove') })).toBeVisible({ timeout: 30000 }); c.mem.pin = true
  }
  await lockFromSettings(c)
}
async function unlockIfLocked(c: Ctx) { if (await c.page.getByRole('heading', { name: LOCKED }).isVisible().catch(() => false)) { await c.ctx.setOffline(false); await unlockWithPassword(c.page, c.A.password) } }
a({ id: 'lock-pin', chain: true, group: 'lock', screen: 'lock', state: 'locked, PIN (6 digits)', reach: withPin })
a({ id: 'lock-pin-wrong', chain: true, group: 'lock', screen: 'lock', state: 'wrong PIN, attempts left', reach: async (c) => { for (const d of '111111') await c.page.getByRole('button', { name: d, exact: true }).click(); await expect(c.page.getByText(t('lockscreen.pinWrong')).first()).toBeVisible({ timeout: 30000 }) } })
a({ id: 'lock-pin-use-password', chain: true, group: 'lock', screen: 'lock', state: 'switch from PIN to password', reach: async (c) => { await c.page.getByRole('button', { name: t('lockscreen.usePassword') }).click(); await sleep(300) } })
a({ id: 'lock-passkey', group: 'lock', screen: 'lock', state: 'passkey unlock offered', reach: async (c) => {
  await unlockIfLocked(c); await addVirtualAuthenticator(c.page, { hasPrf: true })
  await gotoSettings(c.page, t('settings.nav.autolock'))
  await c.page.getByRole('switch', { name: /passkey/i }).first().click({ timeout: 8000 }); await sleep(1500); await lockFromSettings(c)
  await expect(c.page.getByRole('button', { name: t('lockscreen.passkey') })).toBeVisible()
} })

export const STATES: State[] = S
export type { Acct }
