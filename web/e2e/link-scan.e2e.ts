// pass-ext-feel 71: the approver scans the new device's QR with the camera (getUserMedia + a vendored QR decoder), no CDN.
// A fake video capture films the QR shown by the new device; a refused camera falls back to the typed code.
// Clients: the web vault and the extension's vault page (both run ui/src/app/link.ts). Local stack only.
import { chromium, expect, test, type Page } from '@playwright/test'
import { rmSync } from 'node:fs'
import { inShell, newUser, signUpWithVault } from './lib/app.ts'
import { fakeCameraArgs } from './lib/fakecam.ts'
import { t } from './lib/t.ts'
import { launchExtension } from './ext/launch.ts'

const text = async (loc: import('@playwright/test').Locator) => (await loc.first().innerText()).trim()
const BASE = process.env.E2E_BASE_URL ?? 'http://localhost:5175'

/** The new device (B): signed out, shows its QR and codes. */
async function newDevice(browser: import('@playwright/test').Browser) {
  const b = await newUser(browser)
  await b.page.goto('/')
  await b.page.getByRole('button', { name: t('auth.welcome.signin') }).click()
  await b.page.getByRole('button', { name: t('auth.signin.device') }).click()
  const code = (await text(b.page.locator('[aria-label="' + t('link.code') + '"]'))).replace(/[^A-Z0-9]/gi, '')
  const pairing = await text(b.page.locator('[aria-label="' + t('link.pairing') + '"]'))
  const qr = await b.page.locator('.link-qr').first().screenshot()
  return { ...b, code, pairing, qr }
}

async function openApprove(a: Page) {
  await a.getByRole('button', { name: t('shell.account.menu') }).click()
  await a.getByRole('menuitem', { name: t('shell.settings') }).click()
  await a.getByRole('button', { name: t('link.newDevice') }).click()
}

/** Counts getUserMedia calls so a test can show the camera is not touched before the tap. */
const countCamera = (p: Page) => p.addInitScript(() => {
  const md = navigator.mediaDevices
  if (!md) return
  const real = md.getUserMedia.bind(md)
  ;(window as unknown as { __gum: number }).__gum = 0
  md.getUserMedia = (c) => { (window as unknown as { __gum: number }).__gum++; return real(c) }
})
const gum = (p: Page) => p.evaluate(() => (window as unknown as { __gum: number }).__gum)

for (const client of ['web', 'extension'] as const) {
  for (const n of [1, 2, 3]) {
    test(`${client} scan ${n}/3: a QR on another screen approves the waiting sign-in (71)`, async ({ page, browser }) => {
      test.skip(client === 'extension' && test.info().project.name !== 'chromium', 'loads the Chromium build of the extension')
      test.setTimeout(300_000)
      const b = await newDevice(browser)
      const cam = fakeCameraArgs(b.qr)
      let close = async () => {}
      let a: Page
      try {
        if (client === 'web') {
          test.skip(test.info().project.name !== 'chromium', 'fake video capture is a Chromium flag')
          const br = await chromium.launch({ args: cam.args })
          const ctx = await br.newContext({ baseURL: BASE })
          await ctx.grantPermissions(['camera']) // the browser's own prompt, answered yes
          a = await ctx.newPage()
          close = async () => { await br.close() }
          await countCamera(a)
          await signUpWithVault(a)
        } else {
          // the extension is first signed in (QR approved on the web vault), then it approves B by scanning
          const web = page
          await signUpWithVault(web)
          const L = await launchExtension({ headless: true, args: cam.args })
          close = L.close
          // the prompt is answered by --use-fake-ui-for-media-stream (grantPermissions refuses a chrome-extension origin)
          a = await L.ctx.newPage()
          await countCamera(a)
          await a.goto(L.vaultUrl)
          await a.getByRole('button', { name: t('auth.welcome.signin') }).click()
          await a.getByRole('button', { name: t('auth.signin.device') }).click()
          const code = (await text(a.locator('[aria-label="' + t('link.code') + '"]'))).replace(/[^A-Z0-9]/gi, '')
          const pairing = await text(a.locator('[aria-label="' + t('link.pairing') + '"]'))
          await openApprove(web)
          await web.getByLabel(t('approve.linkLabel')).fill(pairing)
          await web.getByLabel(t('approve.codeLabel')).fill(code)
          await web.getByRole('button', { name: t('approve.continue') }).click()
          await web.getByRole('button', { name: t('approve.approve') }).click()
          await expect(inShell(a)).toBeVisible({ timeout: 60_000 })
        }
        await openApprove(a)
        expect(await gum(a)).toBe(0) // nothing asked before the tap
        await a.getByRole('button', { name: t('approve.scan') }).click()
        if (process.env.CAP_DIR) await a.waitForTimeout(800).then(() => a.screenshot({ path: `${process.env.CAP_DIR}/${client}-scan-${n}.png` }))
        await expect(a.getByLabel(t('approve.linkLabel'))).toHaveValue(/^beebeeb-link:/, { timeout: 30_000 })
        expect(await gum(a)).toBe(1)
        await a.getByLabel(t('approve.codeLabel')).fill(b.code)
        await a.getByRole('button', { name: t('approve.continue') }).click()
        const approve = a.getByRole('button', { name: t('approve.approve') })
        await expect(approve).toBeVisible({ timeout: 60_000 })
        await approve.click()
        await expect(a.getByRole('dialog').getByText(t('approve.doneTitle'))).toBeVisible()
        await expect(inShell(b.page)).toBeVisible({ timeout: 60_000 })
      } finally {
        await close()
        await b.ctx.close()
        rmSync(cam.dir, { recursive: true, force: true })
      }
    })
  }

  for (const n of [1, 2, 3]) {
    test(`${client} camera denied ${n}/3: falls back to the typed code (71)`, async ({ page, browser }) => {
      test.skip(client === 'extension' && test.info().project.name !== 'chromium', 'loads the Chromium build of the extension')
      test.setTimeout(300_000)
      const b = await newDevice(browser)
      let close = async () => {}
      let a: Page = page
      try {
        if (client === 'web') {
          await countCamera(a)
          await signUpWithVault(a)
        } else {
          const web = page
          await signUpWithVault(web)
          const L = await launchExtension({ headless: true })
          close = L.close
          a = await L.ctx.newPage()
          await countCamera(a)
          await a.goto(L.vaultUrl)
          await a.getByRole('button', { name: t('auth.welcome.signin') }).click()
          await a.getByRole('button', { name: t('auth.signin.device') }).click()
          const code = (await text(a.locator('[aria-label="' + t('link.code') + '"]'))).replace(/[^A-Z0-9]/gi, '')
          const pairing = await text(a.locator('[aria-label="' + t('link.pairing') + '"]'))
          await openApprove(web)
          await web.getByLabel(t('approve.linkLabel')).fill(pairing)
          await web.getByLabel(t('approve.codeLabel')).fill(code)
          await web.getByRole('button', { name: t('approve.continue') }).click()
          await web.getByRole('button', { name: t('approve.approve') }).click()
          await expect(inShell(a)).toBeVisible({ timeout: 60_000 })
        }
        await openApprove(a)
        expect(await gum(a)).toBe(0)
        // headless Chromium has no prompt UI to press Block on: the refusal is the same NotAllowedError the browser raises
        await a.evaluate(() => { navigator.mediaDevices.getUserMedia = () => Promise.reject(new DOMException('denied', 'NotAllowedError')) })
        await a.getByRole('button', { name: t('approve.scan') }).click()
        await expect(a.getByText(t('approve.denied'))).toBeVisible()
        if (process.env.CAP_DIR) await a.screenshot({ path: `${process.env.CAP_DIR}/${client}-denied-${n}.png` })
        // the typed way still works
        await a.getByLabel(t('approve.linkLabel')).fill(b.pairing)
        await a.getByLabel(t('approve.codeLabel')).fill(b.code)
        await a.getByRole('button', { name: t('approve.continue') }).click()
        await expect(a.getByRole('button', { name: t('approve.approve') })).toBeVisible({ timeout: 60_000 })
        await a.getByRole('button', { name: t('approve.deny') }).click()
      } finally {
        await close()
        await b.ctx.close()
      }
    })
  }
}
