import { expect, test } from 'bun:test'
import { clearSiteIcons, createIcons, iconDomain } from '../src/app/icons.ts'

const mem = () => { const m = new Map<string, string>(); return { m, store: { get: async (k: string) => m.get(k), set: async (k: string, v: string) => { m.set(k, v) }, clear: async () => { m.clear() } } } }
const png = new Uint8Array([137, 80, 78, 71, 1, 2, 3])
const rig = (f: (u: string, i?: RequestInit) => Promise<Response>) => {
  const { m, store } = mem(); const calls: Array<[string, RequestInit | undefined]> = []
  const fetchFn = (async (u: string, i?: RequestInit) => { calls.push([u, i]); return f(u, i) }) as unknown as typeof fetch
  return { m, calls, icon: createIcons({ fetch: fetchFn, store, base: 'http://x.test/api', makeUrl: (b) => 'blob:' + b.length }) }
}

test('hostname of the first website', () => {
  expect(iconDomain('https://Login.GitHub.com/a?b')).toBe('login.github.com')
  expect(iconDomain('github.com')).toBe('github.com')
  expect(iconDomain('')).toBeUndefined(); expect(iconDomain('localhost')).toBeUndefined(); expect(iconDomain('http://a b/')).toBeUndefined()
})

test('asks without credentials, keeps the answer, asks once', async () => {
  const { calls, icon, m } = rig(async () => new Response(png, { status: 200 }))
  expect(await icon('github.com')).toBe('blob:7')
  expect(await icon('github.com')).toBe('blob:7')
  expect(calls.length).toBe(1)
  expect(calls[0]![0]).toBe('http://x.test/api/v1/pass/icons/github.com')
  expect(calls[0]![1]?.credentials).toBe('omit')
  expect(JSON.stringify(calls[0]![1]?.headers ?? {})).not.toMatch(/cookie|authorization/i)
  expect([...m.keys()].length).toBe(1)
})

test('a second module instance reads the session store, not the network', async () => {
  const a = mem(); let n = 0
  const f = (async () => { n++; return new Response(png) }) as unknown as typeof fetch
  await createIcons({ fetch: f, store: a.store, base: 'http://x/api', makeUrl: () => 'u' })('a.com')
  expect(await createIcons({ fetch: f, store: a.store, base: 'http://x/api', makeUrl: () => 'u2' })('a.com')).toBe('u2')
  expect(n).toBe(1)
})

test('204 is kept as none; errors are not kept and answer undefined', async () => {
  const r = rig(async () => new Response(null, { status: 204 }))
  expect(await r.icon('none.com')).toBeUndefined(); expect(await r.icon('none.com')).toBeUndefined(); expect(r.calls.length).toBe(1)
  let ok = false
  const e = rig(async () => { if (!ok) throw new Error('down'); return new Response(png) })
  expect(await e.icon('b.com')).toBeUndefined(); expect(e.m.size).toBe(0)
  ok = true; expect(await e.icon('b.com')).toBe('blob:7')
  const s = rig(async () => new Response('x', { status: 429 }))
  expect(await s.icon('c.com')).toBeUndefined(); expect(s.m.size).toBe(0)
})

test('at most 4 requests at a time', async () => {
  let cur = 0, peak = 0; const gates: Array<() => void> = []
  const { icon } = rig(async () => { cur++; peak = Math.max(peak, cur); await new Promise<void>((r) => gates.push(r)); cur--; return new Response(png) })
  const all = Array.from({ length: 10 }, (_, i) => icon(`s${i}.com`))
  for (let i = 0; i < 50; i++) { await Promise.resolve(); while (gates.length) gates.shift()!() }
  await Promise.all(all)
  expect(peak).toBe(4)
})

test('clearSiteIcons empties the store, and an answer on its way when the lock runs writes nothing back', async () => {
  const { m, store } = mem()
  let release!: () => void
  const gate = new Promise<void>((r) => { release = r })
  let calls = 0
  const fetchFn = (async () => { calls++; await gate; return new Response(png, { status: 200 }) }) as unknown as typeof fetch
  const icon = createIcons({ fetch: fetchFn, store, base: 'http://x.test/api', makeUrl: () => 'blob' })
  const late = icon('late.com')
  for (let i = 0; i < 20; i++) await Promise.resolve()
  expect(calls).toBe(1) // on its way
  await clearSiteIcons()
  release()
  expect(await late).toBeUndefined()
  expect(m.size).toBe(0)
  // the next ask still goes to the network, never to an answer from before the lock
  expect(await icon('late.com')).toBe('blob')
  expect(calls).toBe(2)
  expect(m.get('bb.siteicons.late.com')).toBeDefined()
  await clearSiteIcons()
  expect(m.size).toBe(0)
})

test('a lock that only the worker saw: a page whose answer comes later keeps nothing, and what still waits is not asked', async () => {
  const m = new Map<string, string>()
  let marks = 0
  const store = {
    get: async (k: string) => m.get(k), set: async (k: string, v: string) => { m.set(k, v) }, remove: async (k: string) => { m.delete(k) },
    clear: async () => { marks++; m.clear() }, mark: async () => marks,
  }
  let release!: () => void
  const gate = new Promise<void>((r) => { release = r })
  let calls = 0
  const fetchFn = (async () => { calls++; await gate; return new Response(calls % 2 ? png : null, { status: calls % 2 ? 200 : 204 }) }) as unknown as typeof fetch
  const icon = createIcons({ fetch: fetchFn, store, base: 'http://x.test/api', makeUrl: () => 'blob' })
  const all = ['a.com', 'b.com', 'c.com', 'd.com', 'e.com', 'f.com'].map((d) => icon(d))
  for (let i = 0; i < 20; i++) await Promise.resolve()
  expect(calls).toBe(4)
  await store.clear() // the worker's own clear, not this page's clearSiteIcons
  release()
  expect(await Promise.all(all)).toEqual(Array(6).fill(undefined))
  expect(calls).toBe(4)
  expect(m.size).toBe(0)
})
