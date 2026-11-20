// Shared types and helpers for the fidelity harness. Selectors come from the app's own i18n catalogs (e2e/lib/t.ts), so
// a copy change never breaks a reach step. Local stack only: capture.ts refuses any non-localhost base URL.
import type { Browser, BrowserContext, Page, Route } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { t, tx } from '../e2e/lib/t.ts'

export { t, tx }

export type Acct = { id: string; email: string; password: string; phrase: string[] }
export type Seed = { web: string; accounts: Acct[] }

export const STATE_DIR = process.env.PASS_LOCAL_DIR ?? join(homedir(), '.local/state/pass-local')
export function loadSeed(): Seed {
  // Dev-only credentials of the throwaway local stack (00a). Read, never printed.
  const s = JSON.parse(readFileSync(join(STATE_DIR, 'seed.json'), 'utf8')) as Seed
  if (!/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(s.web)) throw new Error('seed.web is not localhost; refusing')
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
export async function newItemMenu(p: Page, type?: string) {
  await p.getByRole('button', { name: t('shell.newItem') }).first().click()
  if (type) await p.getByRole('menuitem', { name: t(`shell.new.${type}`) }).click()
}
export const editClick = (p: Page) => p.getByRole('button', { name: t('item.edit'), exact: true }).click()

/** Stubs `pattern` with a status + JSON body (sign-in failure states). */
export async function stub(ctx: BrowserContext, pattern: string, status: number, body: object) {
  await ctx.route(pattern, (r: Route) => r.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) }))
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
