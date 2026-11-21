// pf-311: extension logic bugs. (1) a 6-digit PIN can be set in the extension and unlocks after a lock; (2) 20 overlapping popup
// requests never hit wasm "recursive use of an object"; (3) opening the popup 10 times does not hammer the health endpoint (429).
// Local stack only. Own web port: PASS_WEB_PORT=5181..5189.
import { expect, test, type Page } from '@playwright/test'
import { gotoSettings, inShell, lockScreen, typePin } from '../lib/app.ts'
import { signUpWithVault } from './account.ts'
import { t, tx } from '../lib/t.ts'
import { launchExtension, type Launched } from './launch.ts'

test.skip(({ browserName }) => browserName !== 'chromium', 'extension is Chromium only')

async function signInVault(L: Launched, acct: Awaited<ReturnType<typeof signUpWithVault>>): Promise<Page> {
  const v = await L.ctx.newPage()
  await v.goto(L.vaultUrl)
  const welcome = v.getByRole('button', { name: t('auth.welcome.signin') })
  if (await welcome.isVisible().catch(() => false)) await welcome.click()
  await v.getByLabel(t('auth.field.email')).fill(acct.email)
  await v.getByLabel(tx('auth.field.password')).fill(acct.password)
  await v.getByRole('button', { name: tx('auth.signin.submit') }).click()
  const word1 = v.getByLabel(t('auth.phrase.word', { n: 1 }), { exact: true })
  if (await word1.waitFor({ timeout: 30_000 }).then(() => true, () => false)) {
    for (let i = 0; i < 12; i++) await v.getByLabel(t('auth.phrase.word', { n: i + 1 }), { exact: true }).fill(acct.phrase[i]!)
    await v.getByRole('button', { name: t('auth.phrase.submit') }).click()
  }
  await expect(v.getByRole('region', { name: t('itemlist.title') })).toBeVisible({ timeout: 60_000 })
  return v
}

const send = (p: Page, op: string, ...args: unknown[]) =>
  p.evaluate(([o, a]) => (globalThis as any).chrome.runtime.sendMessage({ t: 'popup', op: o, args: a }), [op, args] as const) as Promise<{ ok: boolean; value?: unknown; error?: string }>

test('extension: set a 6-digit PIN, lock, unlock with it', async ({ page }) => {
  test.setTimeout(100_000)
  const acct = await signUpWithVault(page)
  const L = await launchExtension({ headless: true })
  try {
    const v = await signInVault(L, acct)
    expect((await send(v, 'pinValid', '12')).value).toBe(false) // rules come from core: 6 digits
    await gotoSettings(v, t('settings.nav.autolock'))
    await v.getByRole('button', { name: t('settings.pin.set') }).click()
    await v.getByLabel(t('settings.pin.new')).fill('482916')
    await v.getByLabel(t('settings.pin.again')).fill('482916')
    await v.getByRole('button', { name: t('settings.pin.save') }).click()
    await expect(v.getByText(t('settings.pin.done'))).toBeVisible()
    await v.getByRole('button', { name: t('settings.lockNow'), exact: true }).last().click()
    await expect(lockScreen(v)).toBeVisible()
    await typePin(v, '482916')
    await expect(inShell(v)).toBeVisible({ timeout: 60_000 })
    await expect(lockScreen(v)).toHaveCount(0)
  } finally {
    await L.close()
  }
})

test('extension: 20 overlapping popup requests, no re-entrancy error; 10 popup opens, no 429', async ({ page }) => {
  test.setTimeout(100_000)
  const acct = await signUpWithVault(page)
  const L = await launchExtension({ headless: true })
  try {
    const v = await signInVault(L, acct)
    const vaults = (await send(v, 'vaults')).value as { id: string }[]
    const ids = vaults.map((x) => x.id)
    const ops: [string, unknown[]][] = [['vaults', []], ['items', [ids[0]]], ['healthReport', [ids]], ['usage', []], ['members', [ids[0]]]]
    const rs = await Promise.all(Array.from({ length: 20 }, (_, i) => send(v, ...[ops[i % ops.length]![0], ...ops[i % ops.length]![1]] as [string, ...unknown[]])))
    for (const r of rs) expect(r.error ?? '').not.toMatch(/recursive use|unsafe aliasing|already borrowed/i)

    for (let i = 0; i < 10; i++) {
      const popup = await L.ctx.newPage()
      await popup.goto(`chrome-extension://${L.extensionId}/popup.html`)
      const r = await send(popup, 'healthReport', ids)
      expect(r.error ?? '').not.toMatch(/429|too many|rate/i)
      expect(r.ok).toBe(true)
      await popup.close()
    }
  } finally {
    await L.close()
  }
})
