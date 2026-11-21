// Pass web e2e on the LOCAL stack only (never production). Stack: API on E2E_API_URL (default http://localhost:3001/api,
// debug build, Mailpit on :8025 for the sign-up code). The web app is built against that API and served by dev.ts on :5175.
import { defineConfig, devices } from '@playwright/test'
import { existsSync, readdirSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'

export const API_URL = process.env.E2E_API_URL ?? 'http://localhost:3001/api'
if (/beebeeb\.io/.test(API_URL) && !/localhost|127\.0\.0\.1/.test(API_URL)) throw new Error('e2e never runs against production')

const cache = process.env.PLAYWRIGHT_BROWSERS_PATH ?? join(homedir(), '.cache', 'ms-playwright')
const has = (p: string) => existsSync(cache) && readdirSync(cache).some((d) => d.startsWith(p))

export default defineConfig({
  testDir: './e2e',
  testMatch: '**/*.e2e.ts', // not *.spec.ts: `bun test` would pick those up
  timeout: 120_000,
  expect: { timeout: 15_000 },
  fullyParallel: false,
  workers: Number(process.env.E2E_WORKERS ?? 1),
  retries: 0,
  reporter: [['list']],
  use: { baseURL: `http://localhost:${process.env.PASS_WEB_PORT ?? 5175}`, trace: 'retain-on-failure', screenshot: 'only-on-failure', acceptDownloads: true },
  webServer: {
    // Dummy store listing so the onboarding step is on (e2e/onboard.e2e.ts); the real build values come from the release env.
    command: `export BB_DEV=1 BB_API_URL=${API_URL} PASS_EXT_CHROME_URL=https://store.example/chrome PASS_EXT_CHROME_ID=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa; bun run build && bun run dev`,
    url: `http://localhost:${process.env.PASS_WEB_PORT ?? 5175}`,
    reuseExistingServer: true,
    timeout: 180_000,
  },
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    { name: 'firefox', use: { ...devices['Desktop Firefox'] } },
    ...(has('webkit') ? [{ name: 'webkit', use: { ...devices['Desktop Safari'] } }] : []),
  ],
})
