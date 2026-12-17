// Builds the Pass extension against the local API and launches Chromium with it loaded. Local stack only.
import { chromium, type BrowserContext } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { API_URL } from '../../playwright.config.ts'
import { assertLocalBuild } from '../../../extension/scripts/guard.mjs'

const extDir = resolve(import.meta.dirname, '../../../extension')

export type Launched = { ctx: BrowserContext; extensionId: string; vaultUrl: string; close: () => Promise<void> }

/** `bun run build` in extension/ with BB_API_URL = E2E_API_URL (+ BB_E2E=1). Returns the dist path. */
export function buildExtension(): string {
  if (/beebeeb\.io/.test(API_URL) && !/localhost|127\.0\.0\.1/.test(API_URL)) throw new Error('e2e never runs against production')
  execFileSync('bun', ['run', 'build'], { cwd: extDir, stdio: 'inherit', env: { ...process.env, BB_API_URL: API_URL, BB_E2E: '1' } })
  return join(extDir, 'dist')
}

/** headless: Chromium's new headless mode (`--headless=new`), which loads extensions; false needs a display. */
export async function launchExtension(opts: { headless?: boolean; build?: boolean; args?: string[] } = {}): Promise<Launched> {
  const dist = opts.build === false ? join(extDir, 'dist') : buildExtension()
  assertLocalBuild(dist) // aborts before any browser starts (also for build: false)
  const profile = mkdtempSync(join(tmpdir(), 'pass-ext-'))
  const ctx = await chromium.launchPersistentContext(profile, {
    channel: 'chromium', // full Chromium: the headless shell cannot load extensions
    headless: false,
    ...(process.env.FID_SCALE ? { deviceScaleFactor: Number(process.env.FID_SCALE) } : {}), // fidelity capture at 2x
    args: [
      `--disable-extensions-except=${dist}`,
      `--load-extension=${dist}`,
      ...(opts.headless ? ['--headless=new'] : []),
      ...(opts.args ?? []),
    ],
  })
  let sw = ctx.serviceWorkers()[0]
  if (!sw) sw = await ctx.waitForEvent('serviceworker', { timeout: 30_000 })
  const extensionId = new URL(sw.url()).host
  // The one-time "linked to <email>" card would stand in front of the Items list in every spec; mark it as shown.
  await sw.evaluate(() => (globalThis as any).chrome.storage.local.set({ extLinkedShown: 'done' }))
  // First install opens vault.html (production onInstalled). Close it so tests own the only pages and focus.
  const vaultUrl = `chrome-extension://${extensionId}/vault.html`
  const welcome = ctx.pages().find((p) => p.url().startsWith(vaultUrl))
    ?? await ctx.waitForEvent('page', { predicate: (p) => p.url().startsWith(vaultUrl) || p.url() === 'about:blank' || p.url() === '', timeout: 5_000 }).catch(() => undefined)
  if (welcome) {
    await welcome.waitForURL(`${vaultUrl}*`, { timeout: 5_000 }).catch(() => undefined)
    if (welcome.url().startsWith(vaultUrl)) await welcome.close()
  }
  return {
    ctx,
    extensionId,
    vaultUrl,
    close: async () => {
      await ctx.close()
      rmSync(profile, { recursive: true, force: true })
    },
  }
}
