import { expect, test } from 'bun:test'
import { externalReply, HELLO } from '../src/external.ts'
import { readFileSync, existsSync } from 'node:fs'
import { join } from 'node:path'

const PROD = ['https://pass.beebeeb.io/*']
const hello = { type: HELLO }

test('hello from an allowed origin is answered with installed + version only', () => {
  expect(externalReply(hello, 'https://pass.beebeeb.io', PROD, '1.2.3')).toEqual({ installed: true, version: '1.2.3' })
})

test('no answer for another type, shape or origin', () => {
  for (const m of [{ type: 'other' }, {}, null, 'bb-pass-hello', 7, { type: HELLO + 'x' }]) expect(externalReply(m, 'https://pass.beebeeb.io', PROD, '1')).toBeUndefined()
  for (const o of ['https://evil.example', 'http://pass.beebeeb.io', 'https://pass.beebeeb.io.evil.example', 'http://localhost:5173', undefined, 'not a url']) expect(externalReply(hello, o, PROD, '1')).toBeUndefined()
})

test('dev matches allow localhost on any port', () => {
  expect(externalReply(hello, 'http://localhost:5173', [...PROD, 'http://localhost/*'], '1')).toEqual({ installed: true, version: '1' })
})

test('built manifest: prod externally_connectable is only pass.beebeeb.io, with icons', () => {
  // build.ts uses cwd-relative paths, so build in the extension dir into dist and read it
  const cwd = join(import.meta.dir, '..')
  const run = (env: Record<string, string>) => {
    const r = Bun.spawnSync(['bun', 'run', 'build.ts'], { cwd, env: { ...process.env, BB_API_URL: '', BB_RELEASE: '', ...env } })
    expect(r.exitCode).toBe(0)
    return JSON.parse(readFileSync(join(cwd, 'dist/manifest.json'), 'utf8'))
  }
  const prod = run({ BB_RELEASE: '1' })
  expect(prod.externally_connectable).toEqual({ matches: PROD })
  for (const s of ['16', '32', '48', '128']) {
    expect(prod.icons[s]).toBe(`icons/icon-${s}.png`)
    expect(prod.action.default_icon[s]).toBe(`icons/icon-${s}.png`)
    expect(existsSync(join(cwd, 'dist', prod.icons[s]))).toBe(true)
  }
  const dev = run({ BB_API_URL: 'http://localhost:3001/api' })
  expect(dev.externally_connectable.matches).toEqual([...PROD, 'http://localhost/*', 'http://127.0.0.1/*'])
}, 60000)

test('built manifest: prod has no localhost in content_scripts or web_accessible_resources; dev and e2e builds keep them', () => {
  const cwd = join(import.meta.dir, '..')
  const run = (env: Record<string, string>) => {
    const r = Bun.spawnSync(['bun', 'run', 'build.ts'], { cwd, env: { ...process.env, BB_API_URL: '', BB_E2E: '', BB_RELEASE: '', ...env } })
    expect(r.exitCode).toBe(0)
    return JSON.parse(readFileSync(join(cwd, 'dist/manifest.json'), 'utf8'))
  }
  const matches = (m: any): string[] => [...m.content_scripts, ...m.web_accessible_resources].flatMap((x: any) => x.matches)
  const local = (m: string) => m.includes('localhost') || m.includes('127.0.0.1')
  const prod = run({ BB_RELEASE: '1' })
  expect(matches(prod).length).toBeGreaterThan(0)
  expect(matches(prod).some(local)).toBe(false)
  expect(JSON.stringify(prod)).not.toContain('127.0.0.1')
  for (const env of [{ BB_API_URL: 'http://localhost:3001/api' }, { BB_API_URL: 'http://localhost:3001/api', BB_E2E: '1' }] as Record<string, string>[]) {
    const m = run(env)
    for (const x of [...m.content_scripts, ...m.web_accessible_resources]) {
      expect(x.matches).toContain('http://localhost/*')
      expect(x.matches).toContain('http://127.0.0.1/*')
    }
  }
}, 60000)
