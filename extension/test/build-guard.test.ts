import { expect, test } from 'bun:test'
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { assertLocalBuild, checkApiUrl } from '../scripts/guard.mjs'

const cwd = join(import.meta.dir, '..')
const build = (env: Record<string, string>) =>
  Bun.spawnSync(['bun', 'run', 'build.ts'], { cwd, env: { ...process.env, BB_API_URL: '', BB_RELEASE: '', BB_E2E: '', ...env } })

test('unset BB_API_URL fails a dev build', () => {
  const r = build({})
  expect(r.exitCode).not.toBe(0)
  expect(r.stderr.toString()).toContain('BB_API_URL is required')
})

test('a non-local BB_API_URL fails unless BB_RELEASE=1', () => {
  for (const u of ['https://api.beebeeb.io/api', 'https://staging.example/api', 'http://localhost.evil.example/api']) {
    expect(() => checkApiUrl({ BB_API_URL: u })).toThrow()
  }
  expect(build({ BB_API_URL: 'https://api.beebeeb.io/api' }).exitCode).not.toBe(0)
})

test('local hosts pass; release pins the production URL', () => {
  for (const u of ['http://localhost:3001/api', 'http://127.0.0.1:3101/api']) expect(checkApiUrl({ BB_API_URL: u }).release).toBe(false)
  expect(checkApiUrl({ BB_RELEASE: '1' }).release).toBe(true)
  expect(checkApiUrl({ BB_RELEASE: '1', BB_API_URL: 'https://api.beebeeb.io/api' }).release).toBe(true)
  expect(() => checkApiUrl({ BB_RELEASE: '1', BB_API_URL: 'http://localhost:3001/api' })).toThrow()
  expect(() => checkApiUrl({ BB_RELEASE: '1', BB_E2E: '1' })).toThrow()
})

test('assertLocalBuild: refuses a prod-pointing bundle, accepts a local one', () => {
  const d = mkdtempSync(join(tmpdir(), 'guard-'))
  try {
    const prod = join(d, 'prod'), local = join(d, 'local')
    for (const p of [prod, local]) { mkdirSync(p); writeFileSync(join(p, 'manifest.json'), '{}') }
    writeFileSync(join(prod, 'popup.js'), 'var API_URL = "https://api.beebeeb.io/api";')
    writeFileSync(join(local, 'popup.js'), 'var API_URL = "http://localhost:3001/api";')
    expect(() => assertLocalBuild(prod)).toThrow(/GUARD/)
    expect(assertLocalBuild(local)).toBe(local)
    expect(() => assertLocalBuild(join(d, 'missing'))).toThrow()
  } finally { rmSync(d, { recursive: true, force: true }) }
})
