// Screenshot of account A's vault on the local stack: bun run scripts/seed/shot.ts <seed.json> <out.png> [vault]
import '../../fidelity/guard.ts'
import { chromium } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { signIn } from '../../e2e/lib/app.ts'
import { t } from '../../e2e/lib/t.ts'

const [seedPath, out, vault = 'Personal', view] = process.argv.slice(2) // view: an optional sidebar entry to open after the vault, e.g. Trash
if (!seedPath || !out) throw new Error('usage: shot.ts <seed.json> <out.png> [vault] [view]')
const seed = JSON.parse(readFileSync(seedPath, 'utf8')) as { web: string; accounts: { id: string; email: string; password: string; phrase: string[] }[] }
if (!/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(seed.web)) throw new Error('localhost only')
const a = seed.accounts.find((x) => x.id === 'A')!
const browser = await chromium.launch()
try {
  const ctx = await browser.newContext({ baseURL: seed.web, viewport: { width: 1440, height: 900 } })
  const page = await ctx.newPage()
  await signIn(page, a, { restore: true })
  await page.getByRole('navigation', { name: t('shell.nav.label') }).getByRole('button', { name: new RegExp(`^${vault}`) }).first().click()
  if (view) await page.getByRole('navigation', { name: t('shell.nav.label') }).getByRole('button', { name: new RegExp(`^${view}`) }).first().click()
  await page.waitForTimeout(1500)
  await page.screenshot({ path: out })
  console.log(`wrote ${out}`)
} finally { await browser.close() }
