import { expect, test } from 'bun:test'
import { Pass } from '../src/pass.ts'
import { onVaultChanged, onUsageChanged } from '../src/pass/live.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'
import type { WsLike } from '../src/pass/live.ts'

const kv = (): KV => ({ get: async () => ({}), set: async () => {}, remove: async () => {} })
const it = (title: string) => ({ type: 'login', title, fields: [], urls: [], notes: '', created: 1, updated: 1 })
test('socket: url+token, refresh on connect, event emits, lock closes, items moves only changed rows', async () => {
  const socks: (WsLike & { url: string; closed?: boolean })[] = []
  let pulls = 0, full = 0
  const sess = { isUnlocked: () => true, isSignedIn: () => true, signOut() {}, free() {}, lock() {},
    listVaults: async () => [{ id: 'v' }],
    pullItems: async (_v: string, since: number) => {
      if (since === 0) { full++; return { revision: 1, items: [{ id: 'a', revision: 1, deleted: false, item: it('A') }, { id: 'b', revision: 1, deleted: false, item: it('B') }] } }
      pulls++; expect(since).toBe(1) // the list's own revision, whatever the session cache says
      return { revision: 2, items: [{ id: 'a', revision: 2, deleted: false, item: it('A2') }, { id: 'b', revision: 2, deleted: true }, { id: 'c', revision: 2, deleted: false, item: it('C') }] }
    },
    pullChanged: async () => { throw new Error('the list must not use the session cache delta') },
  } as unknown as SessionLike
  const env: Env & { live: any } = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => sess,
    scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    live: { token: () => 'tok', apiBase: 'http://x/api',
      wasm: async () => ({ parseLiveEvent: (t: string) => (t.startsWith('v:') ? { vaultId: t.slice(2), kind: 'vault', revision: 3 } : t.startsWith('u:') ? { vaultId: t.slice(2), kind: 'usage', version: 4 } : null), liveBackoffMs: () => 5, liveUrl: (b: string) => b.replace('http', 'ws') + '/api/v1/pass/ws' }),
      webSocket: (url: string) => { const s: any = { url, onopen: null, onmessage: null, onclose: null, onerror: null, close() { s.closed = true } }; socks.push(s); return s } } }
  const pass = new Pass(env)
  ;(pass as any).core.session = sess
  const got: string[] = []
  onVaultChanged((v) => got.push(v))
  const used: string[] = []
  onUsageChanged((v) => used.push(v))
  const first = await pass.items('v')
  expect(first.map((r) => r.id)).toEqual(['a', 'b']); expect(full).toBe(1)
  await Bun.sleep(5)
  expect(socks[0]!.url).toBe('ws://x/api/v1/pass/ws?token=tok')
  socks[0]!.onopen!(); await Bun.sleep(5)
  expect(got).toEqual(['v'])
  socks[0]!.onmessage!({ data: 'junk' }); socks[0]!.onmessage!({ data: 'v:v' })
  expect(got).toEqual(['v', 'v'])
  socks[0]!.onmessage!({ data: 'u:v' })
  expect(used).toEqual(['v']); expect(got).toEqual(['v', 'v']) // a usage event reaches only usage subscribers
  const next = await pass.items('v')
  expect(next.map((r) => [r.id, r.item.title])).toEqual([['a', 'A2'], ['c', 'C']]); expect(pulls).toBe(1); expect(full).toBe(1)
  socks[0]!.onclose!(); await Bun.sleep(30)
  expect(socks.length).toBe(2)
  ;(pass as any).core.dropSession()
  expect(socks[1]!.closed).toBe(true)
  await Bun.sleep(30)
  expect(socks.length).toBe(2)
})
