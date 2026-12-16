// Captures every state of screens.ts, light and dark, at 1440x900 and 390x844, into out/current/<id>-<theme>-<w>.png and
// out/current/manifest.json. Headless Chromium against the 00a local stack (localhost only). No Rust.
//   bun run fidelity/capture.ts [--only <regex on id>] [--list] [--out <dir>] [--headed] [--base http://localhost:<port>]
import './guard.ts'
import './env.ts'
import { chromium, type Browser, type BrowserContext, type Page } from '@playwright/test'
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { STATES } from './screens.ts'
import { THEMES, VIEWPORTS, dismissOffer, loadSeed, openSession, type Live, type Ctx, type Session, type State, type Viewport } from './lib.ts'

const arg = (n: string) => { const i = process.argv.indexOf(n); return i < 0 ? undefined : process.argv[i + 1] }
const has = (n: string) => process.argv.includes(n)
const OUT = resolve(arg('--out') ?? join(import.meta.dir, 'out/current'))
const only = arg('--only') ? new RegExp(arg('--only')!) : undefined
const states = STATES.filter((s) => !only || only.test(s.id))
const ids = new Set<string>()
for (const s of STATES) { if (ids.has(s.id)) throw new Error(`duplicate state id ${s.id}`); ids.add(s.id) }
const vpsOf = (s: State): Viewport[] => s.viewports ?? ['desktop', 'mobile']

if (has('--list')) {
  for (const s of states) console.log(`${s.id.padEnd(40)} ${s.session.padEnd(7)} ${s.screen} / ${s.state}`)
  console.log(`${states.length} states, ${new Set(states.map((s) => s.screen)).size} screens, ${states.reduce((n, s) => n + vpsOf(s).length * THEMES.length, 0)} shots`)
  process.exit(0)
}

const seed = loadSeed(arg('--base'))
const get = (id: string) => seed.accounts.find((a) => a.id === id)!
const [A, B, C] = [get('A'), get('B'), get('C')]

const live = new Map<Session, Live>()
// A and C share items in the share states; the API allows 20 shares per account per day, which earlier runs on the same stack
// use up (the states then fail on "share limit reached for today"). Local stack only; without docker the states say so themselves.
if (states.some((s) => /^shar/.test(s.screen))) {
  const r = Bun.spawnSync(['bash', join(import.meta.dir, '..', 'scripts', 'pass-local.sh'), 'share-budget'], { stdout: 'ignore', stderr: 'pipe' })
  if (r.exitCode !== 0) console.log(`share budget not refilled: ${r.stderr.toString().trim().split('\n').pop()}`)
}
let browser: Browser
// The anonymous states hit the sign-in and API rate limits; a sign-in right after them can fail until the window passes: try again.
const open = async (session: Session) => {
  for (let i = 0; ; i++) {
    try { return await openSession(browser, seed, session, OUT) } catch (e) { if (session !== 'a' || i >= 3) throw e; console.log(`retry open ${session} in 40 s: ${String((e as Error).message).split('\n')[0]!.slice(0, 80)}`); await new Promise((r) => setTimeout(r, 40000)) }
  }
}

async function closeSession(s: Session) { const l = live.get(s); if (l) { await l.ctx.close().catch(() => {}); live.delete(s) } }

/** Between two states of the signed-in session: back online, no stub routes, unlocked, no dialog left open. */
async function reset(l: Live) {
  await l.ctx.setOffline(false).catch(() => {})
  await l.ctx.unrouteAll({ behavior: 'ignoreErrors' }).catch(() => {})
  const p = l.page
  const locked = p.getByRole('heading', { name: /^(Pass is locked|Enter your password|Enter your PIN)$/ })
  if (await locked.isVisible().catch(() => false)) {
    await p.getByRole('button', { name: /Use password instead/ }).click({ timeout: 1000 }).catch(() => {})
    await p.getByLabel(/^Password$/).fill(A.password); await p.getByRole('button', { name: /^Unlock$/ }).click()
    await p.getByRole('navigation').first().waitFor({ timeout: 60000 })
  }
  await p.keyboard.press('Escape'); await p.keyboard.press('Escape')
  await dismissOffer(p)
  await p.setViewportSize(VIEWPORTS.desktop)
  const clickable = await p.getByRole('navigation', { name: 'Vaults, types and tools' }).getByRole('button', { name: /^Personal/ }).first().click({ trial: true, timeout: 2500 }).then(() => true, () => false)
  if (!clickable) { // a modal Escape does not close, or a half-rendered page: start over from the lock screen
    await p.reload(); await p.getByLabel(/^Password$/).fill(A.password); await p.getByRole('button', { name: /^Unlock$/ }).click()
    await p.getByRole('navigation', { name: 'Vaults, types and tools' }).waitFor({ timeout: 60000 })
    await p.waitForTimeout(600); await dismissOffer(p)
  }
}

type Rec = { id: string; group: string; screen: string; state: string; session: string; frame?: string; status: 'ok' | 'unreachable'; reason?: string; shots: { theme: string; width: number; viewport: Viewport; file: string }[] }
const records: Rec[] = []
// A full run starts clean. A --only run keeps the folder and replaces just its own states in the manifest.
let prior: Rec[] = []
if (only && existsSync(join(OUT, 'manifest.json'))) prior = (JSON.parse(readFileSync(join(OUT, 'manifest.json'), 'utf8')) as { states: Rec[] }).states
else rmSync(OUT, { recursive: true, force: true })
mkdirSync(OUT, { recursive: true })

async function shoot(s: State, page: Page, rec: Rec) {
  await page.waitForTimeout(s.settle ?? 500)
  for (const vp of vpsOf(s)) {
    await page.setViewportSize(VIEWPORTS[vp]); await page.waitForTimeout(250)
    for (const theme of THEMES) {
      await page.emulateMedia({ colorScheme: theme })
      await page.evaluate((th) => { document.documentElement.dataset.theme = th }, theme)
      await page.waitForTimeout(120)
      const file = `${s.id}-${theme}-${VIEWPORTS[vp].width}.png`
      await page.screenshot({ path: join(OUT, file) })
      rec.shots.push({ theme, width: VIEWPORTS[vp].width, viewport: vp, file })
    }
  }
  await page.evaluate(() => { delete document.documentElement.dataset.theme }); await page.emulateMedia({ colorScheme: null }); await page.setViewportSize(VIEWPORTS.desktop)
}

browser = await chromium.launch({ headless: !has('--headed') })
let prevSession: Session | undefined
try {
  for (const s of states) {
    const rec: Rec = { id: s.id, group: s.group, screen: s.screen, state: s.state, session: s.session, frame: s.frame, status: 'ok', shots: [] }
    const t0 = Date.now()
    for (const f of readdirSync(OUT)) if (f === `_failed-${s.id}.png` || f.startsWith(`${s.id}-`) && /^-(light|dark)-\d+\.png$/.test(f.slice(s.id.length))) rmSync(join(OUT, f))
    try {
      if (prevSession && prevSession !== s.session && prevSession !== 'a' && prevSession !== 'c-stub') await closeSession(prevSession)
      if (prevSession === 'signup' && s.session !== 'signup') await closeSession('signup')
      let l = live.get(s.session)
      if (!l || s.session === 'anon') { if (l) await closeSession('anon'); l = await open(s.session); live.set(s.session, l) }
      else if (s.session === 'a' && !s.chain) await reset(l)
      prevSession = s.session
      const ctx: Ctx = { page: l.page, ctx: l.ctx, browser, seed, A, B, C, mem: l.mem }
      await Promise.race([s.reach(ctx), new Promise((_, rej) => setTimeout(() => rej(new Error('reach step timed out after 120 s')), 120000))])
      await shoot(s, l.page, rec)
      console.log(`ok    ${s.id} (${((Date.now() - t0) / 1000).toFixed(1)}s)`)
    } catch (e) {
      rec.status = 'unreachable'; rec.reason = String((e as Error).message ?? e).split('\n').filter(Boolean).slice(0, 3).join(' | ').slice(0, 400)
      console.log(`FAIL  ${s.id}: ${rec.reason}`)
      const l = live.get(s.session)
      if (l) await l.page.screenshot({ path: join(OUT, `_failed-${s.id}.png`) }).catch(() => {})
      if (s.session === 'anon') await closeSession('anon')
      // a broken signed-in session (page crashed or mid-dialog) is rebuilt on the next state
      if (s.session === 'a' && l) await reset(l).catch(async () => { await closeSession('a') })
    }
    records.push(rec)
  }
} finally {
  for (const k of [...live.keys()]) await closeSession(k)
  await browser.close()
}

// merge: inventory order, this run's records over the ones kept from the earlier run
const byId = new Map([...prior, ...records].map((r) => [r.id, r]))
const all = STATES.filter((s) => byId.has(s.id)).map((s) => byId.get(s.id)!)
const manifest = {
  generated: new Date().toISOString(), base: seed.web, viewports: VIEWPORTS, themes: THEMES,
  counts: {
    screens: new Set(all.map((r) => r.screen)).size, states: all.length, themes: THEMES.length, viewports: Object.keys(VIEWPORTS).length,
    written: all.reduce((n, r) => n + r.shots.length, 0), statesOk: all.filter((r) => r.status === 'ok').length, statesUnreachable: all.filter((r) => r.status === 'unreachable').length,
  },
  states: all,
}
writeFileSync(join(OUT, 'manifest.json'), JSON.stringify(manifest, null, 2))
console.log(JSON.stringify(manifest.counts))
