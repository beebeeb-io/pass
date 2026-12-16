// Reaches one state of screens.ts (same steps and session handling as capture.ts) and evaluates JS expressions in the page.
// Prints `ok` or `FAIL: <value>` per check; exit code 1 on any fail. Localhost only.
//   bun run fidelity/assert.ts --base http://localhost:<port> --state <id> [--width 1440|390] [--theme light|dark] --check '<js>' [--check '<js>' ...]
import './guard.ts'
import './env.ts'
import { chromium } from '@playwright/test'
import { STATES } from './screens.ts'
import { THEMES, VIEWPORTS, loadSeed, openSession, type Ctx, type Live, type Session, type State } from './lib.ts'

const args = process.argv.slice(2)
const vals = (n: string) => args.flatMap((a, i) => (a === n && args[i + 1] !== undefined ? [args[i + 1]!] : []))
const one = (n: string) => vals(n)[0]
const stateId = one('--state'), checks = vals('--check')
if (!stateId || !checks.length) { console.error('usage: assert.ts --base <url> --state <id> [--width 1440|390] [--theme light|dark] --check <js> [--check <js> ...]'); process.exit(2) }
const target = STATES.find((s) => s.id === stateId)
if (!target) { console.error(`unknown state ${stateId}`); process.exit(2) }
const width = Number(one('--width') ?? 1440)
const vp = (Object.keys(VIEWPORTS) as (keyof typeof VIEWPORTS)[]).find((k) => VIEWPORTS[k].width === width)
if (!vp) { console.error('--width must be 1440 or 390'); process.exit(2) }
const theme = one('--theme') ?? 'light'
if (!(THEMES as readonly string[]).includes(theme)) { console.error('--theme must be light or dark'); process.exit(2) }

// A chained state continues from the one before it: replay the chain from its head.
const idx = STATES.indexOf(target)
let from = idx
while (from > 0 && STATES[from]!.chain && STATES[from - 1]!.session === target.session) from--
const path: State[] = STATES.slice(from, idx + 1)

const seed = loadSeed(one('--base'))
const get = (id: string) => seed.accounts.find((a) => a.id === id)!
const browser = await chromium.launch({ headless: true })
let failed = false
let l: Live | undefined
try {
  l = await openSession(browser, seed, target.session as Session, '/tmp')
  const ctx: Ctx = { page: l.page, ctx: l.ctx, browser, seed, A: get('A'), B: get('B'), C: get('C'), mem: l.mem }
  for (const s of path) await Promise.race([s.reach(ctx), new Promise((_, rej) => setTimeout(() => rej(new Error('reach step timed out after 120 s')), 120000))])
  await l.page.waitForTimeout(target.settle ?? 500)
  await l.page.setViewportSize(VIEWPORTS[vp]); await l.page.waitForTimeout(250)
  await l.page.emulateMedia({ colorScheme: theme as 'light' | 'dark' })
  await l.page.evaluate((th) => { document.documentElement.dataset.theme = th }, theme)
  await l.page.waitForTimeout(120)
  for (const js of checks) {
    try {
      const v = await l.page.evaluate(`(() => (${js}))()`)
      if (v === true) console.log('ok'); else { failed = true; console.log(`FAIL: ${JSON.stringify(v)}`) }
    } catch (e) { failed = true; console.log(`FAIL: ${String((e as Error).message).split('\n')[0]}`) }
  }
} catch (e) {
  failed = true; console.log(`FAIL: could not reach ${stateId}: ${String((e as Error).message ?? e).split('\n').slice(0, 2).join(' | ')}`)
} finally {
  await l?.ctx.close().catch(() => {}); await browser.close()
}
process.exit(failed ? 1 : 0)
