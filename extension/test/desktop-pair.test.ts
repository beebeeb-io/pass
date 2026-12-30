import { expect, test, beforeEach } from 'bun:test'
import { createDesktopPair, RETRY_ALARM } from '../src/desktop-pair.ts'
import type { DesktopHost, Port } from '../src/desktop-pair.ts'
import type { DesktopPairLike, Env } from '../../ui/src/pass/types.ts'

const tick = () => new Promise((r) => setTimeout(r, 0))

let sent: any[], store: Record<string, unknown>, alarms: string[], cleared: string[], steps: Record<string, any>
let pendingCleared = 0
let rx: (m: unknown) => void, dc: (e?: string) => void
let fromRecordImpl: () => Promise<DesktopPairLike>
let st: 'signed-out' | 'locked' | 'unlocked', locks: number, outs: number, resumed: number

const port = (): Port => ({
  postMessage: (m) => void sent.push(m),
  disconnect: () => {},
  onMessage: { addListener: (cb) => { rx = cb } },
  onDisconnect: { addListener: (cb) => { dc = cb } },
})
// Fake wasm object: receive() answers from `steps[frame.t]`; send(kind) tags the frame.
const fakePair = (): DesktopPairLike => ({
  begin: () => JSON.stringify({ t: 'begin' }),
  receive: (j) => JSON.stringify(steps[JSON.parse(j).t] ?? { send: [] }),
  confirm: () => JSON.stringify({ t: 'confirm' }),
  record: () => new Uint8Array([1, 2]),
  send: (k) => JSON.stringify({ t: 'sent', k }),
})
const env = (): Env => ({
  local: {
    get: async (ks: string[]) => Object.fromEntries(ks.filter((k) => k in store).map((k) => [k, store[k]])),
    set: async (o: Record<string, unknown>) => void Object.assign(store, o),
    remove: async (ks: string[]) => void ks.forEach((k) => delete store[k]),
    keys: async () => Object.keys(store),
  },
  desktopPair: { create: async () => fakePair(), fromRecord: () => fromRecordImpl() },
} as unknown as Env)
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const host = (): DesktopHost => ({
  state: async () => st,
  email: async () => 'a@b.c',
  lock: async () => { locks++; st = 'locked' },
  signOut: async () => { outs++; st = 'signed-out' },
  resumeFromDesktop: async () => { resumed++; st = 'unlocked' },
})
const kinds = () => sent.filter((m) => m.t === 'sent').map((m) => m.k)

async function open(h = host()) {
  store.desktop_pair = new Uint8Array([9])
  const d = createDesktopPair(h, env(), port, { clearPending: async () => void pendingCleared++, alarms: { create: (n) => void alarms.push(n), clear: (n) => void cleared.push(n) }, unlockTimeoutMs: 20 })
  await d.start()
  rx({ t: 'opened' }); await tick()
  return { d, h }
}

beforeEach(() => {
  fromRecordImpl = async () => fakePair()
  pendingCleared = 0; sent = []; store = {}; alarms = []; cleared = []; locks = 0; outs = 0; resumed = 0; st = 'unlocked'
  steps = { opened: { send: [], event: 'opened' }, lock: { send: [], event: 'lock' }, signed_out: { send: [], event: 'signed_out' },
    state: { send: [], event: 'state', app: 'open' }, unlock: { send: [], event: 'unlock' }, app_closed: { send: [], event: 'app_closed' } }
})

test('a received lock locks without sending one', async () => {
  const { h } = await open()
  rx({ t: 'lock' }); await tick()
  expect(locks).toBe(1)
  expect(kinds()).toEqual([])
  expect(await h.state()).toBe('locked')
})

test('a user lock sends exactly one', async () => {
  const { h } = await open()
  await h.lock()
  expect(locks).toBe(1)
  expect(kinds()).toEqual(['lock'])
})

test('the install-time lock sends none', async () => {
  const { d } = await open()
  await d.quietLock()
  expect(locks).toBe(1)
  expect(kinds()).toEqual([])
})

test('a received signed_out signs out and removes desktop_pair, no echo', async () => {
  await open()
  rx({ t: 'signed_out' }); await tick()
  expect(outs).toBe(1)
  expect('desktop_pair' in store).toBe(false)
  expect(kinds()).toEqual([])
})

test('a user sign-out sends signed_out and drops the record', async () => {
  const { h } = await open()
  await h.signOut()
  expect(kinds()).toEqual(['signed_out'])
  expect('desktop_pair' in store).toBe(false)
})

test('app_closed schedules a retry and the status says closed', async () => {
  const { d } = await open()
  rx({ t: 'app_closed' }); await tick()
  expect(alarms).toContain(RETRY_ALARM)
  const s = d.desktopStatus(); await tick(); rx({ t: 'app_closed' }) // the probe asks the host again
  expect(await s).toMatchObject({ app: 'closed', paired: true })
})

test('unpaired status probes the host without sending anything: running app = locked, app_closed = closed', async () => {
  const d = createDesktopPair(host(), env(), port, { alarms: { create: () => {}, clear: () => {} } })
  const s1 = d.desktopStatus(); await tick(); rx({ t: 'app_closed' })
  expect(await s1).toMatchObject({ host: true, app: 'closed', paired: false })
  expect(await d.desktopStatus()).toMatchObject({ app: 'locked', paired: false }) // silence = the app took the hello
  const s3 = d.desktopStatus(); await tick(); dc('Specified native messaging host not found.')
  expect(await s3).toMatchObject({ host: false, app: 'closed' })
  expect(sent).toEqual([]) // a probe never begins a pairing
})

test('unlockWithDesktop sends request_unlock and resolves on the resumed session', async () => {
  st = 'locked'
  const { d, h } = await open()
  const p = d.unlockWithDesktop()
  await tick()
  expect(kinds()).toEqual(['request_unlock'])
  rx({ t: 'unlock' })
  await p
  expect(resumed).toBe(1)
  expect(await h.state()).toBe('unlocked')
})

test('unlockWithDesktop rejects app_closed and timeout', async () => {
  st = 'locked'
  const { d } = await open()
  const p = d.unlockWithDesktop()
  await tick()
  rx({ t: 'app_closed' })
  await expect(p).rejects.toThrow('app_closed')
  const { d: d2 } = await open()
  await expect(d2.unlockWithDesktop()).rejects.toThrow('timeout')
})

test('(a) a transient fromRecord failure keeps the pairing and retries; a bad record drops it', async () => {
  store.desktop_pair = new Uint8Array([9])
  fromRecordImpl = async () => { throw new Error('wasm load failed') }
  const mk = () => createDesktopPair(host(), env(), port, { alarms: { create: (n) => void alarms.push(n), clear: () => {} } })
  await mk().start()
  expect(store.desktop_pair).toBeDefined()
  expect(alarms).toContain(RETRY_ALARM)
  for (const m of ['other_account', 'bad_record']) {
    store.desktop_pair = new Uint8Array([9])
    fromRecordImpl = async () => { throw new Error(m) }
    await mk().start()
    expect('desktop_pair' in store).toBe(false)
  }
})

test('(b) a second unlockWithDesktop does not overwrite the first; the first timer leaves the second alone', async () => {
  st = 'locked'
  const { d } = await open() // timeout 20 ms
  const p1 = d.unlockWithDesktop().then(() => 'ok', (e) => e.message)
  await sleep(12)
  const p2 = d.unlockWithDesktop().then(() => 'ok', (e) => e.message)
  await sleep(12) // the first timed out (t=20), the second is at 12 of 20
  expect(await p1).toBe('timeout')
  rx({ t: 'unlock' })
  expect(await p2).toBe('ok')
})

test('(b) two concurrent requests both resolve on one unlock', async () => {
  st = 'locked'
  const { d } = await open()
  const a = d.unlockWithDesktop(), b = d.unlockWithDesktop()
  await tick()
  rx({ t: 'unlock' })
  await Promise.all([a, b])
  expect(resumed).toBe(1)
})

test('(c) a lock frame arriving while the resume is in flight is still applied', async () => {
  st = 'locked'
  let release!: () => void
  const h = host()
  h.resumeFromDesktop = async () => { await new Promise<void>((r) => { release = r }); resumed++; st = 'unlocked' }
  const { d } = await open(h)
  const p = d.unlockWithDesktop()
  await tick()
  rx({ t: 'unlock' }); await tick()
  rx({ t: 'lock' }); await tick()
  expect((await d.desktopStatus()).app).toBe('locked') // applied while the resume is pending, port still up
  release()
  await p
})

test('a desktop lock frame clears the pending entries', async () => {
  await open()
  rx({ t: 'lock' }); await tick()
  expect(locks).toBe(1)
  expect(pendingCleared).toBe(1)
})

test('a lock frame ends a waiting unlock as refused', async () => {
  st = 'locked'
  const { d } = await open()
  const p = d.unlockWithDesktop()
  p.catch(() => {}) // it is refused before the line below listens
  await tick()
  rx({ t: 'lock' }); await tick()
  let err = ''
  try { await p } catch (e) { err = (e as Error).message }
  expect(err).toBe('refused')
})

test('the first locked state does not, a second one says in_window', async () => {
  st = 'locked'
  const { d } = await open()
  steps.state = { send: [], event: 'state', app: 'locked' }
  const p = d.unlockWithDesktop()
  await tick()
  rx({ t: 'state' }); await tick() // the first after opened: just the greeting
  let settled = false
  void p.then(() => { settled = true }, () => { settled = true })
  await tick()
  expect(settled).toBe(false)
  rx({ t: 'state' }); await tick()
  let err = ''
  try { await p } catch (e) { err = (e as Error).message }
  expect(err).toBe('in_window')
  expect((await d.desktopStatus()).inWindow).toBe(true)
  st = 'unlocked'
  rx({ t: 'unlock' }); await tick()
  expect((await d.desktopStatus()).inWindow).toBe(false)
})

test('an unpaired locked browser is answered without a port', async () => {
  let connects = 0
  const d = createDesktopPair({ ...host(), state: async () => 'locked' }, env(), () => { connects++; return port() }, { alarms: { create: () => {}, clear: () => {} } })
  const s = await d.desktopStatus()
  expect(s).toMatchObject({ host: true, app: 'closed', paired: false })
  expect(connects).toBe(0)
  expect(sent).toEqual([])
})
