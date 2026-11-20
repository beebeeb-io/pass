// pass-link-09 evidence: screenshots of the Pass desktop link UI in the real extension (popup + vault tab), light and dark.
// A web page cannot pair with the desktop, so the extension pages' chrome.runtime.sendMessage is wrapped: only the desktop
// ops (desktopStatus, desktopPairStart/Confirm/Cancel, desktopUnpair) are answered by a fixture; everything else is real.
// Run: E2E_API_URL=http://localhost:3012/api bunx playwright test ui09-shots --project=chromium   (local stack only)
import { expect, test, type Page } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { resolve } from 'node:path'
import { gotoSettings, lockNow, signUpWithVault } from './lib/app.ts'
import { t, tx } from './lib/t.ts'
import { launchExtension } from './ext/launch.ts'

test.skip(({ browserName }) => browserName !== 'chromium', 'extension needs Chromium')

const OUT = resolve(import.meta.dirname, '../../.claude/tasks/verification-evidence/pass-link/ui09-shots')
declare const chrome: any
const DK_FIXTURE = () => {
  const g = globalThis as any
  g.__dk = { host: true, app: 'locked', paired: true, browser: 'Chromium', code: '482 913' }
  const orig = chrome.runtime.sendMessage.bind(chrome.runtime)
  ;(chrome.runtime as any).sendMessage = async (m: any, ...rest: any[]) => {
    if (m?.t === 'popup') {
      const d = g.__dk
      switch (m.op) {
        case 'desktopStatus': return { ok: true, value: { host: d.host, app: d.app, paired: d.paired, browser: d.paired ? d.browser : undefined } }
        case 'desktopPairStart': return { ok: true, value: { code: d.code } }
        case 'desktopPairConfirm': d.paired = true; return { ok: true, value: 'paired' }
        case 'desktopPairCancel': return { ok: true, value: undefined }
        case 'desktopUnpair': d.paired = false; return { ok: true, value: undefined }
        case 'unlockWithDesktop': return { ok: false, error: 'app_closed' }
      }
    }
    return (orig as any)(m, ...rest)
  }
}
const setDk = (p: Page, v: object) => p.evaluate((x) => Object.assign((globalThis as any).__dk, x), v)

test('ui09 screenshots: lock screens and Settings > Beebeeb Pass desktop, light and dark', async ({ page }) => {
  test.setTimeout(300_000)
  mkdirSync(OUT, { recursive: true })
  const acct = await signUpWithVault(page)
  const L = await launchExtension({ headless: false })
  try {
    await L.ctx.addInitScript(DK_FIXTURE)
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
    const open = v.getByRole('button', { name: 'Open my vault' })
    if (await open.waitFor({ timeout: 20_000 }).then(() => true, () => false)) await open.click()
    await expect(v.getByRole('region', { name: t('itemlist.title') })).toBeVisible({ timeout: 60_000 })
    await v.setViewportSize({ width: 1100, height: 760 })

    const themes: ('light' | 'dark')[] = ['light', 'dark']
    const snap = async (p: Page, name: string, theme: 'light' | 'dark') => {
      await p.emulateMedia({ colorScheme: theme })
      await p.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
      await p.waitForTimeout(250)
      await p.screenshot({ path: `${OUT}/${name}-${theme}.png` })
    }
    const settingsDesktop = () => gotoSettings(v, t('settings.nav.desktop'))

    // Settings: not paired (app open), pairing with code, paired
    await setDk(v, { paired: false, app: 'open' })
    await settingsDesktop()
    await expect(v.getByRole('heading', { name: t('settings.desktop.title') })).toBeVisible()
    for (const th of themes) await snap(v, '03-settings-desktop-not-paired', th)
    await v.getByRole('button', { name: t('settings.desktop.pair') }).click()
    await expect(v.getByRole('status', { name: t('settings.desktop.codeLabel') })).toBeVisible()
    for (const th of themes) await snap(v, '04-settings-desktop-pairing-code', th)
    await v.getByRole('button', { name: t('settings.desktop.confirm') }).click()
    await expect(v.getByRole('button', { name: t('settings.desktop.remove') })).toBeVisible()
    for (const th of themes) await snap(v, '05-settings-desktop-paired', th)

    // App lock screen (vault tab) with the desktop button
    await setDk(v, { paired: true, app: 'locked' })
    await lockNow(v)
    await expect(v.getByRole('button', { name: t('lockscreen.desktop') })).toBeVisible()
    for (const th of themes) await snap(v, '02-app-lock-screen-desktop-button', th)

    // Extension popup lock screen
    const popup = await L.ctx.newPage()
    await popup.setViewportSize({ width: 360, height: 520 })
    await popup.goto(`chrome-extension://${L.extensionId}/popup.html`)
    await expect(popup.getByRole('button', { name: t('lockscreen.desktop') })).toBeVisible({ timeout: 30_000 })
    for (const th of themes) await snap(popup, '01-extension-lock-screen-desktop-button', th)
  } finally {
    await L.close()
  }
})
