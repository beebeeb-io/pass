// Shared types and helpers for the fidelity harness. Selectors come from the app's own i18n catalogs (e2e/lib/t.ts), so
// a copy change never breaks a reach step. Local stack only: capture.ts refuses any non-localhost base URL.
import { type Browser, type BrowserContext, type Page, type Route } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { signIn } from '../e2e/lib/app.ts'
import { t, tx } from '../e2e/lib/t.ts'

export { t, tx }

export type Acct = { id: string; email: string; password: string; phrase: string[] }
export type Seed = { web: string; accounts: Acct[] }

export const STATE_DIR = process.env.PASS_LOCAL_DIR ?? join(homedir(), '.local/state/pass-local')
/** localhost / 127.0.0.1 only, any port. */
export const isLocal = (u: string) => /^http:\/\/(localhost|127\.0\.0\.1)(:\d+)?\/?$/.test(u)
/** `base` (--base) replaces seed.web, still localhost only. */
export function loadSeed(base?: string): Seed {
  // Dev-only credentials of the throwaway local stack (00a). Read, never printed.
  const s = JSON.parse(readFileSync(join(STATE_DIR, 'seed.json'), 'utf8')) as Seed
  if (base) s.web = base.replace(/\/$/, '')
  if (!isLocal(s.web)) throw new Error(`${s.web} is not a localhost base URL; refusing`)
  return s
}

export type Session = 'anon' | 'signup' | 'a' | 'c-stub'
export type Viewport = 'desktop' | 'mobile'
export const VIEWPORTS: Record<Viewport, { width: number; height: number }> = {
  desktop: { width: 1440, height: 900 },
  mobile: { width: 390, height: 844 },
}
export const THEMES = ['light', 'dark'] as const

/** What a reach step gets. `mem` lives as long as the session (signup progress, PIN set, ...). */
export type Ctx = { page: Page; ctx: BrowserContext; browser: Browser; seed: Seed; A: Acct; B: Acct; C: Acct; mem: Record<string, unknown> }

export type State = {
  id: string // unique, used in the file name: <id>-<theme>-<width>.png
  group: string
  screen: string // the screen it belongs to (several states per screen)
  state: string // what is different about this state
  session: Session
  reach: (c: Ctx) => Promise<void>
  viewports?: Viewport[] // default both
  settle?: number // ms to wait before the shot, default 500
  chain?: boolean // continues from the previous state of the session (no reset before it)
  frame?: string // the PM frame id when INDEX.md names one (00c owns the full map)
}

/** Kills animation, transitions and the caret so two runs of the same state render the same pixels. */
export const FREEZE_CSS = '*,*::before,*::after{animation:none!important;transition:none!important;caret-color:transparent!important;scroll-behavior:auto!important}'

export const nav = (p: Page) => p.getByRole('navigation', { name: t('shell.nav.label') })
export const list = (p: Page) => p.getByRole('region', { name: t('itemlist.title') })

export async function selectVault(p: Page, name: string) {
  await nav(p).getByRole('button', { name: new RegExp(`^${name}`) }).first().click()
}
export async function openRow(p: Page, title: string) { await list(p).getByText(title).first().click() }
/** The + menu offers six types by their type word (ui.ts typeMenu); every other type is picked in the editor's More menu (editor.ts). */
const MENU_WORD: Record<string, string> = { login: 'Login', note: 'Note', card: 'Card', identity: 'Identity', passkey: 'Passkey', ssh: 'Server' }
const MORE_WORD: Record<string, string> = { password: 'Password', wifi: 'Wi-Fi', api_credential: 'API credential', passport: 'Passport', driver_licence: 'Driver licence', document: 'Document', custom: 'Custom' }
export async function newItemMenu(p: Page, type?: string) {
  await p.getByRole('button', { name: t('shell.newItem') }).first().click()
  if (!type) return
  await p.getByRole('menuitem', { name: MENU_WORD[type] ?? MENU_WORD.login!, exact: true }).click()
  if (!MENU_WORD[type]) {
    await p.getByRole('group', { name: t('editor.type.menu') }).getByRole('button', { name: t('editor.type.more') }).click()
    await p.getByRole('menuitem', { name: MORE_WORD[type]!, exact: true }).click()
  }
}
export const editClick = (p: Page) => p.getByRole('button', { name: t('item.edit'), exact: true }).click()

/** Stubs `pattern` with a status + JSON body (sign-in failure states). */
export async function stub(ctx: BrowserContext, pattern: string, status: number, body: object) {
  await ctx.route(pattern, (r: Route) => r.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) }))
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

export type Live = { ctx: BrowserContext; page: Page; mem: Record<string, unknown> }

/** After a password unlock the app offers a PIN or passkey ("Unlock faster") over the list: not part of any state but lock-offer. */
export async function dismissOffer(p: Page) {
  const b = p.getByRole('button', { name: 'Not now', exact: true })
  if (await b.first().isVisible().catch(() => false)) await b.first().click().catch(() => {})
}

/** A fresh browser context for a session (anon, signup, a, c-stub), freeze CSS injected, signed in where the session says so. */
export async function openSession(browser: Browser, seed: Seed, session: Session, outDir: string): Promise<Live> {
  const ctx = await browser.newContext({ baseURL: seed.web, viewport: VIEWPORTS.desktop, deviceScaleFactor: Number(process.env.FID_SCALE ?? 1) })
  await ctx.addInitScript(`document.addEventListener('DOMContentLoaded',()=>{const s=document.createElement('style');s.textContent=${JSON.stringify(FREEZE_CSS)};document.head.append(s)})`)
  const page = await ctx.newPage()
  const [A, C] = [seed.accounts.find((x) => x.id === 'A')!, seed.accounts.find((x) => x.id === 'C')!]
  const l: Live = { ctx, page, mem: {} }
  if (session === 'a') await signIn(page, A, { restore: true })
  if (session === 'c-stub') try {
    await ctx.route('**/api/v1/pass/**', (r) => r.fulfill({ status: 403, contentType: 'application/json', body: '{"error":"pass_not_enabled"}' }))
    await ctx.route('**/api/v1/auth/me', async (r) => { // BB_PASS_FOR_ALL grants Pass to everyone locally: report the account without it
      const res = await r.fetch(); const j = await res.json().catch(() => ({})) as Record<string, unknown>
      await r.fulfill({ response: res, json: { ...j, products: ['drive'] } })
    })
    await page.goto('/')
    await page.getByRole('button', { name: t('auth.welcome.signin') }).click().catch(() => {})
    await page.getByLabel(t('auth.field.email')).fill(C.email); await page.getByLabel(tx('auth.field.password')).fill(C.password)
    await page.getByRole('button', { name: tx('auth.signin.submit') }).click()
    await page.getByRole('button', { name: /^Check again$/ }).waitFor({ timeout: 90000 }).catch(async () => {
      // a browser without keys may ask for the phrase first; not-enabled is meant to come before it
      for (let i = 0; i < 12; i++) await page.getByLabel(`Word ${i + 1}`, { exact: true }).fill(C.phrase[i]!).catch(() => {})
      await page.getByRole('button', { name: /Restore keys/ }).click().catch(() => {})
      await page.getByRole('button', { name: /^Check again$/ }).waitFor({ timeout: 60000 })
    })
  } catch (e) { await page.screenshot({ path: join(outDir, '_failed-open-c-stub.png') }).catch(() => {}); throw e }
  return l
}
