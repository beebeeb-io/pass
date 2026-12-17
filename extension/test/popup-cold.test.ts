import { expect, test } from 'bun:test'

// pass-ext-feel 56: the popup paints the list it showed last time without waiting for the worker (a busy or waking worker takes 500 ms to answer
// even "state"), and drops that list when the worker then says locked, or says another account. Same tiny DOM as popup-xl.test.ts.
class El {
  children: El[] = []
  listeners: Record<string, (ev?: any) => void> = {}
  attrs: Record<string, string> = {}
  className = ''
  text = ''
  value = ''
  selected = false
  disabled = false
  hidden = false
  style: Record<string, string> = {}
  constructor(public tag: string) {}
  append(...k: (El | string)[]) { for (const x of k) { if (typeof x === 'string') this.text += x; else this.children.push(x) } }
  replaceChildren(...k: (El | string)[]) { this.children = []; this.text = ''; this.append(...k) }
  addEventListener(n: string, f: (ev?: any) => void) { this.listeners[n] = f }
  setAttribute(k: string, v: string) { this.attrs[k] = v; if (k === 'value') this.value = v }
  removeAttribute(k: string) { delete this.attrs[k] }
  focus() {}
  querySelector(sel: string): El | null { const c = sel.replace('.', ''); return this.all().find((e) => e !== this && e.className.split(' ').includes(c)) ?? null }
  remove() {}
  all(): El[] { return [this, ...this.children.flatMap((c) => c.all())] }
  get content(): string { return this.text + this.children.map((c) => c.content).join(' ') }
}

const g = globalThis as any
let app = new El('div')
let vaults: any[] = []
let itemsError: string | undefined
let itemRows: any[] = []
let sessionStore: Record<string, any> = {}
let state: Promise<string> | string = 'unlocked'
let email = 'ada@example.com'
let onMsg: ((m: any, s: any) => boolean) | undefined
const mk = () => {
  sessionStore = {}
  app = new El('div')
  g.document = { getElementById: () => app, createElement: (t: string) => new El(t), body: new El('body'), addEventListener() {}, createElementNS: (_n: string, t: string) => new El(t) }
  g.chrome = {
    storage: {
      local: { get: async () => ({}), set: async () => {}, remove: async () => {} },
      session: { get: async (k: string) => (k in sessionStore ? { [k]: sessionStore[k] } : {}), set: async (o: any) => void Object.assign(sessionStore, o), remove: async (k: string) => void delete sessionStore[k] },
    },
    tabs: { query: async () => [] },
    runtime: {
      id: 'me',
      onMessage: { addListener: (f: any) => { onMsg = f } },
      sendMessage: async (m: { op: string }) => {
        if (m.op === 'state') return { ok: true, value: await state }
        if (m.op === 'email') return { ok: true, value: email }
        if (m.op === 'lockInfo') return { ok: true, value: { pin: false, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false } }
        if (m.op === 'vaults') return { ok: true, value: vaults }
        if (m.op === 'items') return itemsError ? { ok: false, error: itemsError } : { ok: true, value: itemRows }
        if (m.op === 'lastUsed') return { ok: true, value: {} }
        return { ok: true, value: undefined }
      },
    },
  }
}
const tick = () => new Promise((r) => setTimeout(r, 50))

const cacheOf = (account: string) => ({
  account, vaultId: 'v1', kinds: ['all'], vaults: [{ id: 'v1', role: 'owner', name: 'Personal', revision: 1, icon: '' }],
  entries: [{ k: 'h', label: 'A' }, { k: 'r', id: 'i1', title: 'Cached Bank Login', type: 'login', sub: 'ada', first: true, last: true }],
})
const setup = (account = 'ada@example.com') => {
  mk(); itemsError = undefined; itemRows = []; state = 'unlocked'; email = 'ada@example.com'
  vaults = [{ id: 'v1', role: 'owner', name: 'Personal', revision: 1, icon: '' }]
  sessionStore['popup:list'] = cacheOf(account)
}

// pass-ext-feel 86: the cache names every item, so it is never painted before the worker has said "unlocked".
test('the worker has not answered: no cached title is painted (and none at any frame)', async () => {
  setup()
  state = new Promise<string>(() => undefined)
  // @ts-ignore query string gives a fresh module instance
  await import('../src/popup.ts?cold1')
  await tick()
  expect(app.content).not.toContain('Cached Bank Login')
})

test('locked: no frame ever holds a cached title', async () => {
  setup()
  state = 'locked'
  const seen: string[] = []
  const iv = setInterval(() => seen.push(app.content), 0)
  // @ts-ignore
  await import('../src/popup.ts?cold4')
  await tick()
  clearInterval(iv)
  expect(seen.some((s) => s.includes('Cached Bank Login'))).toBe(false)
})

test('the worker says locked: the cached titles are dropped and the unlock screen shows', async () => {
  setup()
  state = 'locked'
  // @ts-ignore
  await import('../src/popup.ts?cold2')
  await tick()
  expect(app.content).not.toContain('Cached Bank Login')
  expect(app.content).toContain('Unlock')
  expect(sessionStore['popup:list']).toBeUndefined()
})

test('the worker says another account: the cached titles are dropped, the fresh list shows', async () => {
  setup('grace@example.com')
  itemRows = [{ id: 'n1', revision: 1, item: { v: 2, type: 'login', title: 'Fresh Login', created: 1, updated: 1, fields: [], urls: [] } }]
  // @ts-ignore
  await import('../src/popup.ts?cold3')
  await tick()
  expect(app.content).not.toContain('Cached Bank Login')
  expect(app.content).toContain('Fresh Login')
})
