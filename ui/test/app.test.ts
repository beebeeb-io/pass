import { expect, test } from 'bun:test'
import { genLengthOk, importCounts, importLine, strengthLabel } from '../src/app/model.ts'
import { normAutoLock, normHost, Pass } from '../src/pass.ts'
import type { Env, KV } from '../src/pass.ts'

test('import line shows counts and skips', () => {
  expect(importLine({ total: 0, counts: {}, skipped: [] }, 'V')).toBe('Nothing to import')
  expect(importLine({ total: 3, counts: { login: 3 }, skipped: [{ label: 'x', reason: 'r' }] }, 'Personal')).toBe('Import 3 items into Personal (1 skipped)')
  expect(importLine({ total: 1, counts: { note: 1 }, skipped: [] }, 'V')).toBe('Import 1 item into V')
})
test('import preview counts every type and adds up to the total', () => {
  const counts = { login: 3, wifi: 1, passport: 1, driver_licence: 2, ssh: 1, custom: 1, future_type: 2 }
  const total = Object.values(counts).reduce((a, b) => a + b, 0)
  const line = importCounts({ total, counts: counts as any, skipped: [] })
  expect(line).toBe('3 logins, 1 custom items, 1 wi-fi networks, 1 ssh keys, 1 passports, 2 driver licences, 2 other')
  expect(line.split(', ').reduce((a, x) => a + Number(x.split(' ')[0]), 0)).toBe(total)
})
test('generator helpers', () => {
  expect(genLengthOk(7)).toBe(false); expect(genLengthOk(20)).toBe(true); expect(genLengthOk(41)).toBe(false)
  expect(strengthLabel(40)).toBe('Weak · 40 bits'); expect(strengthLabel(120)).toBe('Very strong · 120 bits')
})
test('auto-lock and never-offer normalisation', () => {
  expect(normAutoLock(5)).toBe(5); expect(normAutoLock(7)).toBe(43200); expect(normAutoLock('abc')).toBe(43200)
  expect(normAutoLock(0)).toBe(43200); expect(normAutoLock(0.05)).toBe(0.05); expect(normAutoLock(15)).toBe(15); expect(normAutoLock(undefined)).toBe(43200); expect(normAutoLock(null)).toBe(43200)
  expect(normAutoLock(1440)).toBe(1440); expect(normAutoLock(10080)).toBe(10080)
  expect(normHost(' https://WWW.Example.com/login ')).toBe('example.com')
})

const kv = (): KV => {
  const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
test('auto-lock setting is stored, applied to the lock timer and survives a worker restart', async () => {
  const local = kv(); const sched: number[] = []
  const mk = () => new Pass({ local, fetch: (async () => new Response('{}')) as any, makeSession: async () => { throw new Error('x') }, scheduleLock: (m) => void sched.push(m), cancelLock() {}, writeClipboard: async () => {} } satisfies Env)
  const p = mk()
  expect(await p.autoLockMinutes()).toBe(43200)
  expect(await p.setAutoLockMinutes(5)).toBe(5)
  expect(await p.setAutoLockMinutes(999)).toBe(43200)
  await p.setAutoLockMinutes(30)
  const p2 = mk()
  await p2.state()
  p2.touch()
  expect(sched.at(-1)).toBe(30)
})
test('never-offer list adds, normalises and removes hosts', async () => {
  const p = new Pass({ local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => { throw new Error('x') }, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {} })
  expect(await p.setNeverOffer('https://www.Bank.nl/x', true)).toEqual(['bank.nl'])
  expect(await p.setNeverOffer('', true)).toEqual(['bank.nl'])
  expect(await p.setNeverOffer('bank.nl', false)).toEqual([])
})
test('import needs an unlocked session', async () => {
  const p = new Pass({ local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => { throw new Error('x') }, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, importPreview: async () => ({ total: 0, counts: {}, skipped: [] }) })
  await expect(p.importPreview('1pux', new Uint8Array())).rejects.toThrow('locked')
  await expect(p.importCommit('v', '1pux', 'AAAA')).rejects.toThrow('locked')
})

test('never-offer removes an old un-normalised entry', async () => {
  const local = kv(); await local.set({ neverOffer: ['www.github.com'] })
  const p = new Pass({ local, fetch: (async () => new Response('{}')) as any, makeSession: async () => { throw new Error('x') }, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {} })
  expect(await p.setNeverOffer('github.com', false)).toEqual([])
})
test('totp needs an unlocked session', async () => {
  const p = new Pass({ local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => { throw new Error('x') }, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, totpState: async () => ({}) as any })
  await expect(p.totp('JBSWY3DPEHPK3PXP')).rejects.toThrow('locked')
})

test('send viewer: a 410 that mentions used-up is "used up", a bare expiry is "expired"', async () => {
  const { goneIsExpired } = await import('../src/app/send.ts')
  expect(goneIsExpired('http 410: send expired or used up')).toBe(false)
  expect(goneIsExpired('http 410: views exhausted')).toBe(false)
  expect(goneIsExpired('http 410: gone')).toBe(false)
  expect(goneIsExpired('http 410: link expired')).toBe(true)
  const { goneReason } = await import('../src/app/send.ts')
  const b = (r: string) => `http 410: {"error":"gone","message":"send expired or used up","reason":"${r}"}`
  expect(goneReason(b('used_up'))).toBe('used_up')
  expect(goneReason(b('expired'))).toBe('expired')
  expect(goneReason(b('revoked'))).toBe('revoked')
  expect(goneReason('http 410: link expired')).toBe('expired')
  expect(goneReason('http 410: gone')).toBe('used_up')
})
