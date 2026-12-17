import './guard.ts'
import { chromium, devices } from '@playwright/test'
import { loadSeed } from './lib.ts'
import { signIn } from '../e2e/lib/app.ts'
const seed = loadSeed('http://localhost:5175'); const A = seed.accounts.find((x) => x.id === 'A')!
const out = '../board/evidence/pass-mobile/real'
const b = await chromium.launch()
const ctx = await b.newContext({ ...devices['iPhone 13'], baseURL: seed.web })
const p = await ctx.newPage(); await signIn(p, A, { restore: true }); await p.waitForTimeout(1500)
await p.getByRole('button', { name: 'Not now' }).click().catch(() => {})
await p.locator('.navtoggle').click(); await p.getByRole('button', { name: 'Settings' }).or(p.locator('[aria-label=Settings]')).first().click().catch(async () => { await p.locator('button.ib[title=Settings]').click() })
await p.waitForTimeout(800); await p.screenshot({ path: `${out}/390-settings.png` })
await p.getByText('Auto-lock', { exact: true }).first().tap(); await p.waitForTimeout(800)
await p.screenshot({ path: `${out}/390-autolock.png` })
console.log(JSON.stringify(await p.evaluate(() => { const r = (s: string) => document.querySelector(s)?.getBoundingClientRect().left; const btns = [...document.querySelectorAll('button')].filter((x) => /PIN|passkey/i.test(x.textContent ?? '')).map((x) => ({ t: x.textContent?.trim(), h: Math.round(x.getBoundingClientRect().height), w: Math.round(x.getBoundingClientRect().width) })); const groups = [...document.querySelectorAll('.group')].map((g) => Math.round(g.getBoundingClientRect().left)); return { btns, groups, sw: document.documentElement.scrollWidth } })))
await b.close()
