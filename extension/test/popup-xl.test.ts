import { expect, test } from 'bun:test'

// XL4 (a 401 on render lands on the session-ended screen, never the raw HTTP body) and XL6 (a vault chooser; the
// default vault is one the user can write to). Same tiny DOM as popup-entitlement.test.ts.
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
        if (m.op === 'state') return { ok: true, value: 'unlocked' }
        if (m.op === 'email') return { ok: true, value: 'ada@example.com' }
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

test('XL4: a 401 while listing items shows the session-ended screen, not the raw body', async () => {
  mk()
  vaults = [{ id: 'v1', role: 'owner', name: 'Personal', revision: 1, icon: '' }]
  itemsError = 'http 401: {"error":"unauthorized"}'
  // @ts-ignore query string gives a fresh module instance
  await import('../src/popup.ts?xl4')
  await tick()
  expect(app.content).toContain('Your session ended')
  expect(app.content).not.toContain('http 401')
})

test('XL6: with several vaults the popup has a vault chooser and defaults to a writable one', async () => {
  mk()
  vaults = [
    { id: 'ro', role: 'viewer', name: 'Shared read-only', revision: 1, icon: '' },
    { id: 'w', role: 'owner', name: 'Work', revision: 1, icon: '' },
  ]
  itemsError = undefined
  // @ts-ignore query string gives a fresh module instance
  await import('../src/popup.ts?xl6')
  await tick()
  // the vault switcher (frame 16): the title button shows the vault the popup opened on, a writable one
  const btn = app.all().find((e) => e.tag === 'button' && e.className === 'vault-btn')
  expect(btn).toBeDefined()
  expect(btn!.content).toContain('Work')
  expect(btn!.content).not.toContain('Shared read-only')
})

test('pass-firefox-07: an open detail re-reads its item on bb-vault-changed', async () => {
  mk()
  vaults = [{ id: 'v1', role: 'owner', name: 'Personal', revision: 1, icon: '' }]
  itemsError = undefined
  const row = (title: string, url: string) => ({ id: 'i1', revision: 1, item: { type: 'login', title, fields: [], urls: [url], notes: '', updated: 1, tags: [] } })
  itemRows = [row('Example', 'https://old.example')]
  // @ts-ignore query string gives a fresh module instance
  await import('../src/popup.ts?pf07')
  await tick()
  const rowBtn = app.all().find((e) => e.className.startsWith('row'))!
  rowBtn.listeners.click?.()
  await tick()
  expect(app.content).toContain('https://old.example')
  itemRows = [row('Example', 'https://new.example')]
  onMsg!({ t: 'bb-vault-changed' }, { id: 'me' })
  await tick()
  expect(app.content).toContain('https://new.example')
  expect(app.content).not.toContain('https://old.example')
  expect(app.content).toContain('Back') // still on the detail, not the list
  itemRows = []
  onMsg!({ t: 'bb-vault-changed' }, { id: 'me' })
  await tick()
  expect(app.content).toContain('Personal') // item gone: fresh list (the home bar names the vault)
  expect(app.content).not.toContain('old.example')
})

test('the list kept for the next open holds titles and subtitles only, never a password or a code secret', async () => {
  mk()
  sessionStore = {}
  vaults = [{ id: 'v1', role: 'owner', name: 'Personal', revision: 1, icon: '' }]
  itemsError = undefined
  itemRows = [{ id: 'a', revision: 1, item: { type: 'login', title: 'Acme', urls: ['https://acme.test'], notes: 'secret note', created: 1, updated: 1, totp: 'JBSWY3DPEHPK3PXP',
    fields: [{ id: 'u', name: 'Username', kind: 'text', value: 'ada' }, { id: 'p', name: 'Password', kind: 'hidden', value: 'hunter2-hunter2' }] } }]
  // @ts-ignore query string gives a fresh module instance
  await import('../src/popup.ts?cache')
  await tick()
  const kept = JSON.stringify(sessionStore)
  expect(kept).toContain('Acme')
  expect(kept).toContain('ada')
  for (const secret of ['hunter2', 'JBSWY3DPEHPK3PXP', 'secret note']) expect(kept).not.toContain(secret)
  itemRows = []
})
