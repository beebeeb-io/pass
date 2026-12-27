import { expect, test, beforeEach } from 'bun:test'
import { readFileSync, readdirSync } from 'node:fs'
import { remotePass } from '../src/remote.ts'
import { DESKTOP_OPS, PICK_OPS, POPUP_OPS } from '../src/messages.ts'
import { createReadCache } from '../src/worker-cache.ts'
import type { Webauthn } from '../../ui/src/pass/types.ts'

type Call = { op: string; args: unknown[] }
let calls: Call[]
let replies: Record<string, unknown>

beforeEach(() => {
  calls = []
  replies = { passkeyEnrollBegin: '{"publicKey":{}}', passkeyUnlockBegin: '{"publicKey":{}}' }
  ;(globalThis as any).chrome = {
    runtime: {
      sendMessage: async (m: { op: string; args: unknown[] }) => {
        calls.push({ op: m.op, args: m.args })
        return { ok: true, value: replies[m.op] }
      },
    },
  }
})

const prf = new Uint8Array([1, 2, 3, 250])
const prfB64 = btoa(String.fromCharCode(...prf))
const wa = (log: string[], withPrf = true): Webauthn => ({
  create: async () => { log.push('create'); return { attestationJson: '{}', credentialId: 'cid', prf: withPrf ? prf : undefined, prfEnabled: withPrf } },
  get: async () => { log.push('get'); return { assertionJson: '{}', prf } },
})

test('enrolPasskey: begin, navigator.create page-side, finish with base64 bytes', async () => {
  const log: string[] = []
  await remotePass(wa(log)).enrollPasskey()
  expect(log).toEqual(['create'])
  expect(calls.map((c) => c.op)).toEqual(['passkeyEnrollBegin', 'passkeyEnrollFinish'])
  expect(calls[1].args).toEqual(['cid', prfB64])
})

test('unlockWithPasskey: begin, navigator.get page-side, finish with base64 bytes', async () => {
  const log: string[] = []
  await remotePass(wa(log)).unlockWithPasskey()
  expect(log).toEqual(['get'])
  expect(calls.map((c) => c.op)).toEqual(['passkeyUnlockBegin', 'passkeyUnlockFinish'])
  expect(calls[1].args).toEqual([prfB64])
})

test('the page-side ceremony ops never go to the worker', async () => {
  await remotePass(wa([])).enrollPasskey()
  await remotePass(wa([])).unlockWithPasskey()
  expect(calls.some((c) => c.op === 'enrollPasskey' || c.op === 'unlockWithPasskey')).toBe(false)
})

test('lockInfo passes the worker passkeyAvailable through (extension unlock is not hidden)', async () => {
  replies.lockInfo = { pin: false, passkey: true, passkeyAvailable: true, attempts: 0, waitUntilMs: 0, sessionEnded: false }
  expect((await remotePass(wa([])).lockInfo()).passkeyAvailable).toBe(true)
})

test('item-share ops cross the proxy; attemptsLeft survives a failed reply', async () => {
  const api = remotePass()
  await api.myItemShares!(); await api.revokeItemShare!('s1'); await api.markCompared!('u1', 'fp')
  expect(calls.map((c) => c.op)).toEqual(['myItemShares', 'revokeItemShare', 'markCompared'])
  ;(globalThis as any).chrome.runtime.sendMessage = async () => ({ ok: false, error: 'pin_wrong', attemptsLeft: 2 })
  const e = await api.unlockWithPin('1').catch((x) => x)
  expect(e.message).toBe('pin_wrong'); expect(e.attemptsLeft).toBe(2)
})

// A page checks an optional method with `?.`, so one that is missing here is a button or a list that silently is not there.
const LEFT_OUT: Record<string, string> = {
  signUpMinLength: 'answers at once, without a promise, and a message can not; the page shows its own minimum then',
}
test('every optional method a page calls crosses the proxy, and the worker takes it', () => {
  const ui = new URL('../../ui/src/', import.meta.url)
  const types = readFileSync(new URL('pass/types.ts', ui), 'utf8')
  const from = types.indexOf('export interface PassApi {')
  const optional = [...types.slice(from, types.indexOf('\n}\n', from)).matchAll(/^  (\w+)\?\(/gm)].map((m) => m[1]!)
  expect(optional).toContain('vaultInvites')
  const app = new URL('app/', ui)
  const pages = readdirSync(app).filter((f) => f.endsWith('.ts')).map((f) => readFileSync(new URL(f, app), 'utf8')).join('\n')
  const called = optional.filter((n) => new RegExp(`pass(\\?|!)?\\.${n}\\b`).test(pages))
  const api = remotePass(wa([])) as unknown as Record<string, unknown>
  const ops: readonly string[] = [...POPUP_OPS, ...DESKTOP_OPS, ...PICK_OPS]
  expect(called.filter((n) => !(n in LEFT_OUT) && !(typeof api[n] === 'function' && ops.includes(n)))).toEqual([])
  expect(Object.keys(LEFT_OUT).filter((n) => typeof api[n] === 'function')).toEqual([])
})

test('an owner sees and approves an invite, and a contact is accepted and removed, through the worker', async () => {
  const api = remotePass(wa([]))
  await api.vaultInvites!('v1', true); await api.approveInvite('v1', 'i1', 'a@x.nl'); await api.emergencyAccept!('g1'); await api.emergencyRemove!('g1')
  expect(calls.map((c) => [c.op, c.args[0]])).toEqual([['vaultInvites', 'v1'], ['approveInvite', 'v1'], ['emergencyAccept', 'g1'], ['emergencyRemove', 'g1']])
})

test('a quiet read never comes from the cache, and the next plain read gets its answer; a removed contact empties it', () => {
  let n = 0
  const cache = createReadCache((_m, _s, send) => { send({ ok: true, value: ++n }); return true }, () => true)
  const ask = (op: string, ...args: unknown[]): unknown => { let v: unknown; cache.onMessage({ t: 'popup', op, args }, {} as never, (r) => { v = (r as { value: unknown }).value }); return v }
  expect(ask('emergencyList')).toBe(1)
  expect(ask('emergencyList')).toBe(1)
  expect(ask('emergencyList', true)).toBe(2)
  expect(ask('emergencyList')).toBe(2)
  ask('emergencyRemove', 'g1')
  expect(ask('emergencyList')).toBe(4)
  cache.clear()
})

test('while the worker is waking a call is sent again; one that was cut off halfway is not', async () => {
  let tries = 0
  const say = (error: string, until: number) => { tries = 0; (globalThis as any).chrome.runtime.sendMessage = async () => { if (++tries < until) throw new Error(error); return { ok: true, value: 'unlocked' } } }
  say('Could not establish connection. Receiving end does not exist.', 3)
  expect(await remotePass(wa([])).state()).toBe('unlocked')
  expect(tries).toBe(3)
  say('The message channel closed before a response was received', 3)
  await expect(remotePass(wa([])).state()).rejects.toThrow('not responding')
  expect(tries).toBe(1)
})
