import { expect, test, beforeEach } from 'bun:test'
import { remotePass } from '../src/remote.ts'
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
