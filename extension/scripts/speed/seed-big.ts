// Seeds the speed account THROUGH THE REAL WEB APP (headless Chromium -> real API; all crypto in the wasm client), like web/scripts/seed/seed.ts.
// Localhost only. pf-big@beebeeb.io: 1243 logins in 3 vaults (Personal 520, Work 430, Family 293), every 4th with a one-time code, plus
// 3 logins for the measure page http://localhost:8123 (two in Personal, one in Work), plus password-health fixtures: weak (Weak fixture 1..6, one
// to fix per run in the real check), reused (Reused fixture A/B), http, and a 2FA-capable host (github.com) without a code. Dev account, nothing real.
//   cd web && bun run ../extension/scripts/speed/seed-big.ts      (web/ supplies @playwright/test)
// Env: PASS_WEB_URL (default http://localhost:5175), E2E_MAILPIT_URL (default http://localhost:8026), SPEED_OUT (credentials, default
// ~/.local/state/pass-local/seed-big.json, mode 600; never printed).
import '../../../web/fidelity/guard.ts'
import { mkdirSync, writeFileSync, chmodSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { homedir } from 'node:os'

const WEB = process.env.PASS_WEB_URL ?? 'http://localhost:5175'
if (!/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(WEB)) throw new Error('seed runs on localhost only')
process.env.E2E_MAILPIT_URL ??= 'http://localhost:8026'
const OUT = process.env.SPEED_OUT ?? join(homedir(), '.local/state/pass-local/seed-big.json')
const root = new URL('../../../web/', import.meta.url).pathname
const { chromium } = await import(join(root, 'node_modules/@playwright/test/index.mjs'))
const { signUp, createFirstVault, openTool } = await import(join(root, 'e2e/lib/app.ts'))
const { t } = await import(join(root, 'e2e/lib/t.ts'))
const { writeBeebeebFile } = await import(join(root, 'scripts/seed/data.ts'))
const { expect } = await import(join(root, 'node_modules/@playwright/test/index.mjs'))

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const SIZES = [['Personal', 520], ['Work', 430], ['Family', 293]] as const
let n = 0
const uid = () => `00000000-0000-4000-8000-${String(++n).padStart(12, '0')}`
const login = (title: string, url: string, user: string, totp: boolean, pw?: string) => ({
  id: uid(),
  item: {
    v: 2, type: 'login', title, created: 1_700_000_000_000 + n * 1000, updated: 1_700_000_000_000 + n * 1000,
    fields: [{ id: uid(), name: 'Username', kind: 'text', value: user }, { id: uid(), name: 'Password', kind: 'hidden', value: pw ?? `pw-${n}-Zx9!kQ${n % 97}` }],
    sections: [], urls: [url], ...(totp ? { totp: 'otpauth://totp/Seed?secret=JBSWY3DPEHPK3PXP&issuer=Seed' } : {}), notes: '', tags: [], favorite: false, pinned: false, passkeys: [], attachments: [],
  },
})
const vaultItems = (name: string, count: number, extra: unknown[]) => {
  const items: unknown[] = [...extra]
  for (let i = items.length; i < count; i++) {
    const host = `site${name.toLowerCase()}${String(i).padStart(4, '0')}.example.com`
    items.push(login(`${name} account ${String(i).padStart(4, '0')}`, `https://${host}`, `user${i}@example.com`, i % 4 === 0))
  }
  return items
}
const TEST = 'http://localhost:8123'
const extras: Record<string, unknown[]> = {
  Personal: [login('Measure page (main)', TEST, 'ada@example.com', true), login('Measure page (second)', TEST, 'ada.l', false)],
  Work: [login('Measure page (work)', TEST, 'ada@work', false),
    login('Weak fixture 1', 'https://weak1.example.com', 'ada', true, 'password1'), login('Weak fixture 2', 'https://weak2.example.com', 'ada', true, 'qwerty12'),
    login('Weak fixture 3', 'https://weak3.example.com', 'ada', true, 'letmein1'),
    login('Weak fixture 4', 'https://weak4.example.com', 'ada', true, 'iloveyou1'), login('Weak fixture 5', 'https://weak5.example.com', 'ada', true, 'abc12345'),
    login('Weak fixture 6', 'https://weak6.example.com', 'ada', true, 'monkey123'),
    login('Reused fixture A', 'https://reuseda.example.com', 'ada', true, 'Shared-Reuse-Pw-7!kq'), login('Reused fixture B', 'https://reusedb.example.com', 'ada', true, 'Shared-Reuse-Pw-7!kq'),
    login('Http fixture', 'http://http.example.com', 'ada', true), login('No 2FA fixture', 'https://github.com', 'ada-dev', false)],
}

const browser = await chromium.launch()
try {
  const ctx = await browser.newContext({ baseURL: WEB, viewport: { width: 1440, height: 900 } })
  const page = await ctx.newPage()
  const acct = await signUp(page, { email: process.env.SEED_EMAIL ?? 'pf-big@beebeeb.io' })
  await page.getByRole('button', { name: t('signup.done.open') }).click()
  await createFirstVault(page, 'Personal')
  for (const [name] of SIZES.slice(1)) {
    await page.getByRole('button', { name: t('vaults.new'), exact: true }).click()
    await page.getByRole('textbox', { name: t('vaults.name'), exact: true }).fill(name)
    await page.getByRole('button', { name: t('vaults.add') }).click()
    await expect(page.getByRole('textbox', { name: t('vaults.name'), exact: true })).toHaveCount(0)
  }
  mkdirSync(dirname(OUT), { recursive: true })
  writeFileSync(OUT, JSON.stringify({ email: acct.email, password: acct.password, phrase: acct.phrase.join(' '), web: WEB }), { mode: 0o600 })
  const tmp = join(dirname(OUT), 'seed-big-files')
  mkdirSync(tmp, { recursive: true })
  for (const [name, count] of SIZES) for (let attempt = 1; ; attempt++) try {
    const path = writeBeebeebFile(tmp, { name, items: vaultItems(name, count, extras[name] ?? []) })
    await page.getByRole('navigation', { name: t('shell.nav.label') }).getByRole('button', { name: new RegExp(`^${name}`) }).first().click()
    await openTool(page, 'shell.importExport')
    await page.getByLabel(t('import.source.search')).fill('Beebeeb')
    await page.locator('.imp-src').filter({ hasText: /Beebeeb Pass/ }).first().click()
    await page.getByLabel(t('import.file.label')).setInputFiles(path)
    const { FILE_PASSWORD } = await import(join(root, 'scripts/seed/data.ts'))
    await page.getByLabel(t('import.password.label')).fill(FILE_PASSWORD)
    await page.getByRole('button', { name: t('import.password.open') }).click()
    const commit = page.getByRole('button', { name: /^Import \d+ items? into/ })
    await expect(commit).toHaveAttribute('aria-label', new RegExp(name), { timeout: 120_000 })
    await commit.click()
    await expect(page.getByRole('heading', { name: /Import finished|Imported with some items left out/ })).toBeVisible({ timeout: 300_000 })
    console.log(`  seed-big: imported ${name} (${count} logins)`)
    break
  } catch (e) { if (attempt >= 3) throw e; console.log(`  seed-big: ${name} failed (try ${attempt}), retrying: ${String(e).slice(0, 120)}`); await page.reload().catch(() => {}); await sleep(1500) }
  mkdirSync(dirname(OUT), { recursive: true })
  writeFileSync(OUT, JSON.stringify({ email: acct.email, password: acct.password, phrase: acct.phrase.join(' '), web: WEB }), { mode: 0o600 })
  chmodSync(OUT, 0o600)
  console.log(`seed-big: done, 1243 logins in 3 vaults, credentials in ${OUT}`)
} finally { await browser.close() }
