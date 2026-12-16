// Signs A, B and C (from seed.json) in through the real UI. Localhost only. Usage: bun run scripts/seed/verify.ts [seed.json]
import '../../fidelity/guard.ts'
import { chromium } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { t } from '../../e2e/lib/t.ts'
import { signIn } from '../../e2e/lib/app.ts'

const file = process.argv[2] ?? join(homedir(), '.local/state/pass-local/seed.json')
const seed = JSON.parse(readFileSync(file, 'utf8')) as { web: string; accounts: { id: string; email: string; password: string; phrase: string[] }[] }
if (!/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(seed.web)) throw new Error('localhost only')
const browser = await chromium.launch()
let bad = 0
for (const a of seed.accounts.filter((x) => 'ABC'.includes(x.id))) {
  const ctx = await browser.newContext({ baseURL: seed.web })
  const page = await ctx.newPage()
  try {
    await signIn(page, a, { restore: true }).catch(async (e) => { // C has no vault by design: the "create your first vault" screen counts
      if (!(await page.getByLabel(t('vaults.none.name')).isVisible().catch(() => false))) throw e
    })
    console.log(`  ${a.id} signed in`)
  } catch (e) { bad++; console.log(`  ${a.id} FAILED: ${String(e).split('\n')[0]}`) }
  await ctx.close()
}
await browser.close()
process.exit(bad ? 1 : 0)
