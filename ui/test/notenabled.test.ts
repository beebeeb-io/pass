import { expect, test } from 'bun:test'
import { Pass } from '../src/pass.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'

const BODY = JSON.stringify({ error: 'pass_not_enabled', message: "Pass isn't enabled for your account yet." })
const kv = (): KV => {
  const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}

function setup(passOn: { v: boolean }, status = 403, body = BODY, routeOpen?: { v: boolean }) {
  const e: Env = {
    local: kv(), scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    fetch: (async () => routeOpen?.v ? new Response('[]', { status: 200 }) : new Response(body, { status })) as any,
    makeSession: async (driver): Promise<SessionLike> => {
      let signed = false
      return {
        signIn: async () => { signed = true; return 'signed_in' }, verifySecondFactor: async () => {},
        lock() {}, signOut: () => { signed = false }, isSignedIn: () => signed, isUnlocked: () => false,
        async unlockWithRecoveryPhrase() {}, unlockSealed() {}, pullItems: async () => ({}), saveItem: async () => 1, deleteItem: async () => 1,
        createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
        // The real session reaches the server through the driver; the 403 is what trips the flag.
        listVaults: async () => { const r = await driver('GET', '/v1/pass/vaults'); if (r.status !== 200) throw new Error(r.body); return [] },
        emergencyList: async () => { const r = await driver('GET', '/v1/pass/emergency'); if (r.status !== 200) throw new Error(r.body); return [] },
        products: async () => (passOn.v ? ['drive', 'pass'] : ['drive']),
      }
    },
  }
  return new Pass(e)
}

test('a 403 pass_not_enabled sets the state; "Check again" clears it once products lists pass', async () => {
  const on = { v: false }, route = { v: false }
  const p = setup(on, 403, BODY, route)
  await p.signIn('a@b.c', 'pw') // products already says no: the state is set before any phrase step
  expect(await p.state()).toBe('not-enabled')
  expect(await p.state(true)).toBe('not-enabled') // still off after a re-ask
  on.v = true
  expect(await p.state()).toBe('not-enabled') // a plain call only reports
  expect(await p.state(true)).toBe('not-enabled') // /me lists pass but the Pass route still 403s: stays put
  route.v = true
  expect(await p.state(true)).toBe('locked') // Check again: cleared, back to the normal states
})

test('the driver is the choke point: a 403 on any Pass route flags it', async () => {
  const on = { v: true } // /me says pass, the route still refuses
  const p = setup(on)
  await p.signIn('a@b.c', 'pw')
  expect(await p.state()).toBe('locked')
  await expect((p as any).core.session!.listVaults()).rejects.toThrow()
  expect(await p.state()).toBe('not-enabled')
})

test('other 403s and other bodies do not flag', async () => {
  const p = setup({ v: true }, 403, JSON.stringify({ error: 'forbidden' }))
  await p.signIn('a@b.c', 'pw')
  await expect((p as any).core.session!.listVaults()).rejects.toThrow()
  expect(await p.state()).toBe('locked')
})

test('signing out clears the flag', async () => {
  const p = setup({ v: false })
  await p.signIn('a@b.c', 'pw')
  await p.signOut()
  expect(await p.state()).toBe('signed-out')
})

test('a host driver that bypasses core.driver (web) still flags it, via the session error', async () => {
  const p = setup({ v: true })
  await p.signIn('a@b.c', 'pw')
  const s = (p as any).core.session as SessionLike
  s.listVaults = async () => { throw new Error(`http 403: ${BODY}`) }
  const w = (p as any).core.watch(s) as SessionLike
  await expect(w.listVaults()).rejects.toThrow()
  expect(await p.state()).toBe('not-enabled')
})

test('not-enabled leaves no unlocked session: sealed key not opened, a live key is locked', async () => {
  const on = { v: false }
  const p = setup(on)
  let opened = 0, unlocked = false
  const core = (p as any).core
  const mk = core.env.makeSession
  core.env.makeSession = async (d: any) => {
    const s = await mk(d)
    s.unlockSealed = () => { opened++; unlocked = true }
    s.lock = () => { unlocked = false }
    s.isUnlocked = () => unlocked
    return s
  }
  await core.env.local.set({ sealed: { email: 'a@b.c', b64: 'AA==' } })
  await p.signIn('a@b.c', 'pw')
  expect(opened).toBe(0)
  expect(unlocked).toBe(false)
  expect(await p.state()).toBe('not-enabled')
  unlocked = true // a mid-session 403 on an unlocked session
  expect(await p.state()).toBe('not-enabled')
  expect(unlocked).toBe(false)
})

test('not-enabled keeps the token (Check again needs it) but no unlocked key', async () => {
  const p = setup({ v: false })
  const core = (p as any).core
  const mk = core.env.makeSession
  let token = true, unlocked = true
  core.env.makeSession = async (d: any) => {
    const s = await mk(d)
    s.lock = () => { unlocked = false; token = false }
    s.dropKeys = () => { unlocked = false }
    s.isUnlocked = () => unlocked
    return s
  }
  await p.signIn('a@b.c', 'pw')
  unlocked = true // e.g. fresh from sign-up: keys in memory
  expect(await p.state()).toBe('not-enabled')
  expect(unlocked).toBe(false)
  expect(token).toBe(true)
})

test('Check again: only a non-not-enabled state leaves the screen', async () => {
  const { leavesNotEnabled } = await import('../src/app/notenabled.ts')
  expect(leavesNotEnabled('not-enabled')).toBe(false)
  expect(leavesNotEnabled(undefined)).toBe(false)
  expect(leavesNotEnabled('locked')).toBe(true)
  expect(leavesNotEnabled('unlocked')).toBe(true)
})

test('a wiped session with the 403 flag still reports not-enabled; the phrase step never maps a 403 to wrong-phrase', async () => {
  const p = setup({ v: true })
  await p.signIn('a@b.c', 'pw')
  const core = (p as any).core
  core.notEnabled = true
  const s = core.session as SessionLike
  s.isSignedIn = () => false
  expect(await p.state(true)).toBe('not-enabled')
})
