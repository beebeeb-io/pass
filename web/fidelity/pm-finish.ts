import './guard.ts'
import { webkit, chromium, devices } from '@playwright/test'
import { loadSeed } from './lib.ts'
import { signIn } from '../e2e/lib/app.ts'
const seed = loadSeed('http://localhost:5175'); const A = seed.accounts.find((x) => x.id === 'A')!
const out = '/home/example/code/beebeeb.io/board/evidence/pass-mobile/w4'
const say = (k: string, v: unknown) => console.log(k, JSON.stringify(v))
const wk = await webkit.connect('ws://127.0.0.1:3055/')
const ch = await chromium.launch()
for (const [name, b, dev] of [['wk390', wk, devices['iPhone 13']], ['ch1440', ch, { viewport: { width: 1440, height: 900 } }]] as const) {
  const m = name === 'wk390'
  const ctx = await b.newContext({ ...dev, baseURL: seed.web })
  const p = await ctx.newPage(); await signIn(p, A, { restore: true }); await p.waitForTimeout(1500)
  await p.getByRole('button', { name: 'Not now' }).click().catch(() => {})
  const tap = (l: any) => (m ? l.tap() : l.click())
  const shot = (n: string) => p.screenshot({ path: `${out}/${name}-${n}.png` })
  say(name + ' 1 viewport', await p.evaluate(() => ({ ih: innerHeight, sh: document.documentElement.scrollHeight, sw: document.documentElement.scrollWidth })))
  if (m) { await tap(p.locator('.navtoggle')); await p.waitForTimeout(500)
    say(name + ' 1 drawer', await p.evaluate(() => { const it = [...document.querySelector('nav')!.querySelectorAll('a,button')]; return { bottom: it[it.length - 1].getBoundingClientRect().bottom, ih: innerHeight } })); await shot('1-drawer')
    await p.getByText('Personal', { exact: true }).first().tap().catch(() => {}); await p.waitForTimeout(500)
    if (await p.locator('.navtoggle[aria-expanded=true]').count()) await p.touchscreen.tap(385, 300) }
  await shot('2-list')
  say(name + ' 6 plus', await p.locator('.newround').count() ? await p.locator('.newround').evaluate((e) => ({ c: getComputedStyle(e).color, bg: getComputedStyle(e).backgroundColor, svg: getComputedStyle(e.querySelector('svg')!).color })) : 'desktop button')
  const rows = p.locator('.il-row'); say(name + ' rows', await rows.count())
  await tap(rows.first()); await p.waitForTimeout(900)
  say(name + ' 2 oneTap', await p.evaluate(() => ({ edit: !![...document.querySelectorAll('button')].find((x) => x.textContent?.trim() === 'Edit') })))
  await shot('2-one-tap')
  if (m) { await p.goBack(); await p.waitForTimeout(600)
    say(name + ' 3 backToList', { rows: await p.locator('.il-row').count(), detailEdit: !![...await p.locator('button').allTextContents()].find((x) => x.trim() === 'Edit'), url: p.url() }); await shot('3-back-list') }
  if (m) { await tap(p.locator('.navtoggle')); await p.waitForTimeout(400); await tap(p.locator('button.ib[title=Settings]').or(p.getByRole('button', { name: 'Settings' })).first()); await p.waitForTimeout(800) }
  else await p.locator('button.ib[title=Settings]').or(p.getByRole('button', { name: 'Settings' })).first().click().catch(() => {})
  await p.waitForTimeout(500); await shot('7-settings-index')
  const left = () => p.evaluate(() => { const r: any = {}; document.querySelectorAll('.set-main *').forEach(() => {}); const els = [...document.querySelectorAll('.set-main .set-row, .set-main .group, .set-main h1, .set-main h2, .set-main .row')].slice(0, 6).map((e) => Math.round(e.getBoundingClientRect().left)); const hair = [...document.querySelectorAll('*')].filter((e) => { const s = getComputedStyle(e); return parseFloat(s.borderRightWidth) > 0 && s.borderRightStyle !== 'none' && e.getBoundingClientRect().right > 380 && e.getBoundingClientRect().width > 0 && s.visibility !== 'hidden' && e.getBoundingClientRect().height > 100 }).map((e) => e.className); return { lefts: els, hair, sw: document.documentElement.scrollWidth } })
  say(name + ' 7 index', await left())
  const idxUrl = p.url(), idxAuto = await p.getByText('Auto-lock', { exact: true }).count()
  const pinCount = () => p.locator('button').filter({ hasText: /PIN|passkey/i }).count(), idxPin = await pinCount()
  await tap(p.getByText('Auto-lock', { exact: true }).first()); await p.waitForTimeout(800); await shot('7-autolock')
  say(name + ' 7 autolock', await left())
  say(name + ' 7 pinBtns', await p.evaluate(() => [...document.querySelectorAll('button')].filter((x) => /PIN|passkey/i.test(x.textContent ?? '')).map((x) => ({ t: x.textContent?.trim(), h: Math.round(x.getBoundingClientRect().height) }))))
  if (m) { await p.goBack(); await p.waitForTimeout(600); say(name + ' 3 settingsBack', { urlIsIndex: p.url() === idxUrl, autolockSameAsIndex: (await p.getByText('Auto-lock', { exact: true }).count()) === idxAuto, pinBtnsSameAsIndex: (await pinCount()) === idxPin }); await shot('3-settings-back') }
  // items 4 and 5: own SSH key paste, attachments on every type (editor opened, nothing saved)
  const ATT = { name: 'pm-finish.txt', mimeType: 'text/plain', buffer: Buffer.from('attachment proof') }
  const leave = async () => { await p.goBack().catch(() => {}); await p.waitForTimeout(500); const lv = p.getByRole('button', { name: 'Leave', exact: true }); if (await lv.count()) await tap(lv); await p.waitForTimeout(500) }
  const openNew = async (label: string) => { if (m && !(await p.locator('.newround').isVisible().catch(() => false))) { await tap(p.locator('.navtoggle')); await p.waitForTimeout(300) }
    await tap(p.locator('.newround').or(p.getByRole('button', { name: 'New item' })).first()); await tap(p.getByRole('menuitem', { name: label })); await p.waitForTimeout(500) }
  if (m) { if (!(await p.locator('.navtoggle').isVisible().catch(() => false))) { await p.goBack(); await p.waitForTimeout(600) } if (await p.locator('.navtoggle').isVisible().catch(() => false)) await tap(p.locator('.navtoggle')); await p.waitForTimeout(300); await tap(p.getByText('Personal', { exact: true }).first()).catch(() => {}); await p.waitForTimeout(500) }
  const attRes: Record<string, unknown> = {}
  for (const [type, label] of [['login', 'Login'], ['note', 'Secure note'], ['card', 'Card'], ['identity', 'Identity'], ['password', 'Password'], ['ssh', 'Server or SSH key'], ['wifi', 'Wi-Fi'], ['api_credential', 'API credential'], ['passport', 'Passport'], ['driver_licence', 'Driver licence'], ['document', 'Document'], ['custom', 'Custom item']] as const) {
    try { await openNew(label)
      const btn = p.getByRole('button', { name: 'Add attachment' }); await btn.scrollIntoViewIfNeeded()
      await p.locator('.ed-att input[type=file]').setInputFiles(ATT); await p.waitForTimeout(300)
      attRes[type] = { addBtn: await btn.isVisible(), listed: await p.locator('.ed-att').getByText(/pm-finish\.txt/).count() }
      if (type === 'ssh') { await shot('4-ssh-new')
        await tap(p.getByRole('button', { name: 'Use my own key' })); await p.waitForTimeout(300)
        await p.getByLabel('Public key').first().fill('ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIK9GhwFmHADb7cMg+AgBzQV0QGRdg6Ee8o4EFlqB1QEm user@host'); await p.waitForTimeout(1200)
        say(name + ' 4 ownKey', await p.evaluate(() => ({ err: document.querySelector('.ed-ssh-err')?.textContent?.trim() ?? '', fp: [...document.querySelectorAll('input')].map((i) => i.value).find((v) => v.startsWith('SHA256:')) ?? null, saveDisabled: (document.querySelector('button[type=submit]') as HTMLButtonElement | null)?.disabled ?? null })))
        await p.getByLabel('Public key').first().fill('not a key'); await p.waitForTimeout(1200)
        say(name + ' 4 badKey', await p.evaluate(() => ({ err: document.querySelector('.ed-ssh-err')?.textContent?.trim() ?? '', saveDisabled: (document.querySelector('button[type=submit]') as HTMLButtonElement | null)?.disabled ?? null })))
        await shot('4-ssh-own') }
    } catch (e) { attRes[type] = 'ERR ' + String(e).slice(0, 120) }
    await leave() }
  say(name + ' 5 attachments', attRes)
  await ctx.close()
}
await wk.close(); await ch.close()
