import './guard.ts'
import { chromium, devices } from '@playwright/test'
import { loadSeed } from './lib.ts'
import { signIn } from '../e2e/lib/app.ts'
const seed = loadSeed('http://localhost:5175'); const A = seed.accounts.find((x) => x.id === 'A')!
const out = '../board/evidence/pass-mobile/real'
const b = await chromium.launch()
const say = (k: string, v: unknown) => console.log(k, JSON.stringify(v))
for (const [name, dev] of [['390', devices['iPhone 13']], ['1440', { viewport: { width: 1440, height: 900 } }]] as const) {
  const ctx = await b.newContext({ ...dev, baseURL: seed.web })
  const p = await ctx.newPage(); await signIn(p, A, { restore: true }); await p.waitForTimeout(1500)
  await p.getByRole('button', { name: 'Not now' }).click().catch(() => {})
  if (name === '390') await p.locator('.navtoggle').click()
  await p.getByText('Personal', { exact: true }).first().click(); await p.waitForTimeout(600); if (name === '390' && await p.locator('.navtoggle[aria-expanded=true]').count()) await p.touchscreen.tap(385, 300); await p.waitForTimeout(300); if (name === '390') await p.screenshot({ path: out + '/390-postclick.png' })
  say(name + ' vp', await p.evaluate(() => ({ ih: innerHeight, sh: document.documentElement.scrollHeight, sw: document.documentElement.scrollWidth })))
  const nr = p.locator('.newround'); say(name + ' plus', await nr.count() ? await nr.evaluate((e) => { const s = getComputedStyle(e); return { c: s.color, bg: s.backgroundColor, svg: getComputedStyle(e.querySelector('svg')!).color } }) : 'none (desktop uses button.primary)')
  await p.screenshot({ path: `${out}/${name}-list.png` })
  if (name === '390') { await p.locator('.navtoggle').click(); await p.waitForTimeout(400)
    say('drawer', await p.evaluate(() => { const n = document.querySelector('nav')!; const items = [...n.querySelectorAll('a,button')]; const last = items[items.length - 1].getBoundingClientRect(); return { last: items[items.length - 1].textContent, bottom: last.bottom, ih: innerHeight } }))
    await p.screenshot({ path: `${out}/390-drawer.png` }); await p.touchscreen.tap(385, 300); await p.waitForTimeout(400) }
  const rows = p.locator('.il-row'); say(name + ' rows', await rows.count())
  const before = await p.evaluate(() => document.body.innerText.length)
  await (name === '390' ? rows.first().tap() : rows.first().click()); await p.waitForTimeout(900)
  say(name + ' afterOneTap', await p.evaluate(() => ({ editBtn: !![...document.querySelectorAll('button')].find((x) => x.textContent?.trim() === 'Edit'), hist: history.length })))
  await p.screenshot({ path: `${out}/${name}-after-one-tap.png` })
  await p.goBack().catch(() => {}); await p.waitForTimeout(500); say(name + ' afterBack', p.url())
  await ctx.close()
}
await b.close()
