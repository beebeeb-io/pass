import { expect, test } from 'bun:test'
import { Locked, Pass } from '../src/pass.ts'
import type { Env, KV, SessionLike } from '../src/pass.ts'
import { setSlotRunner } from '../src/pass/items.ts'

const kv = (): KV => {
  const d: Record<string, any> = {}
  return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
async function unlocked(extra: object): Promise<Pass> {
  setSlotRunner((f) => f()) // the web app: no worker queue
  const s = {
    signIn: async () => 'signed_in', unlockWithRecoveryPhrase: async () => {}, isSignedIn: () => true, isUnlocked: () => true,
    lock: () => {}, signOut: () => {}, free: () => {}, signOutRemote: async () => {},
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }], pullItems: async () => ({ revision: 1, items: [] }), ...extra,
  } as unknown as SessionLike
  const e: Env = { local: kv(), fetch: (async () => new Response('{}')) as any, makeSession: async () => s,
    scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array(1) }
  const p = new Pass(e)
  await p.signIn('a@b.c', 'pw'); await p.unlockWithPhrase('x', 'pw')
  return p
}

test('one check at a time for the same vaults', async () => {
  let starts = 0, freed = 0
  const ends: Array<() => void> = []
  const p = await unlocked({ healthStart: async () => {
    starts++
    return { local: () => ({ weak: [{ vault_id: 'v', item_id: 'i' }] }), free: () => { freed++ },
      finish: () => new Promise((r) => ends.push(() => r({ breached: [{ vault_id: 'v', item_id: 'i' }] }))) }
  } })
  const a = p.healthReport(['v']), b = p.healthReport(['v'], true)
  await Bun.sleep(5)
  expect(starts).toBe(1)
  expect((await p.healthLocal(['v'])).weak).toEqual(['i']) // answers while the lookups still run
  expect([starts, freed]).toEqual([2, 1])
  ends[0]!()
  expect((await a).breached).toEqual(['i'])
  expect(await b).toEqual(await a)
  expect(freed).toBe(2)
  const c = p.healthReport(['v']) // the first one is over: a new check
  await Bun.sleep(5)
  expect(starts).toBe(3)
  ends[1]!()
  await c
})

test('a finished file frees its job', async () => {
  const log: string[] = []
  const entry = { id: 'a', name: 'a.txt', mime: 'text/plain', size: 1, chunks: 1, key: '' }
  const p = await unlocked({ attachJob: (v: string, i: string) => {
    log.push(`job ${v} ${i}`)
    return { upload: async () => { await Bun.sleep(2); log.push('up'); return entry },
      download: async () => { await Bun.sleep(2); log.push('down'); throw new Error('network') }, free: () => { log.push('free') } }
  } })
  expect((await p.attachUpload('v', 'i', 'a.txt', 'text/plain', new Uint8Array(1))).id).toBe('a')
  expect(log).toEqual(['job v i', 'up', 'free'])
  await expect(p.attachDownload('v', 'i', 'a')).rejects.toThrow('network')
  expect(log.slice(3)).toEqual(['job v i', 'down', 'free']) // a failed one too
})

test('a check that ends after a lock gives nothing', async () => {
  let end!: () => void
  const p = await unlocked({ healthStart: async () => ({ local: () => ({}), free: () => {}, finish: () => new Promise((r) => { end = () => r({}) }) }) })
  const late = p.healthReport(['v']).catch((e: unknown) => e)
  await Bun.sleep(5)
  await p.lock()
  end()
  expect(await late).toBeInstanceOf(Locked)
})

test('a file that a lock came in front of is told on the lock screen', async () => {
  const p = await unlocked({ attachJob: () => { throw new Error('not reached') } })
  await p.lock()
  await expect(p.attachUpload('v', 'i', 'a.txt', 'text/plain', new Uint8Array(1))).rejects.toBeInstanceOf(Locked)
  expect((p as unknown as { core: { cutWrite: boolean } }).core.cutWrite).toBe(true)
})

test('an import that a lock stopped is told on the lock screen; one that is over is not', async () => {
  let answer: () => Promise<unknown> = async () => ({ imported: 1, failed: [], wait: 60, job: 'j' })
  const p = await unlocked({ importCommit: () => answer(), importContinue: async () => { throw new Error('import_gone') } })
  await p.importCommit('v', '1pux', new Uint8Array(1))
  await p.lock()
  expect(await p.lockInfo()).toMatchObject({ cutImport: true, cut: false })
  const q = await unlocked({ importCommit: () => answer(), importContinue: async () => { throw new Error('import_gone') } })
  await q.importCommit('v', '1pux', new Uint8Array(1))
  await expect(q.importContinue('j')).rejects.toThrow('import_gone')
  answer = async () => { throw new Error('not a file of 1Password') }
  await expect(q.importCommit('v', '1pux', new Uint8Array(1))).rejects.toThrow('not a file')
  await q.lock()
  expect(await q.lockInfo()).toMatchObject({ cutImport: false, cut: false })
})
