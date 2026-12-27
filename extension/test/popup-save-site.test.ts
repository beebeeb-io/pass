import { expect, test } from 'bun:test'

// P59: Save in the popup editor with a website typed into the open Add field but not yet added saves that website with the
// item; a bad address shows the same sentence as Enter and saves nothing. Same tiny DOM as popup-xl.test.ts, plus what the editor touches.
class El {
  children: El[] = []
  listeners: Record<string, ((ev?: any) => void)[]> = {}
  attrs: Record<string, string> = {}
  className = ''
  text = ''
  contentText = ''
  value = ''
  selected = false
  disabled = false
  hidden = false
  style: Record<string, any> = {}
  tagName: string
  classList = {
    add: (...c: string[]) => { const s = new Set(this.className.split(/\s+/).filter(Boolean)); c.forEach((x) => s.add(x)); this.className = [...s].join(' ') },
    remove: (...c: string[]) => { const s = new Set(this.className.split(/\s+/).filter(Boolean)); c.forEach((x) => s.delete(x)); this.className = [...s].join(' ') },
    toggle: (c: string, on?: boolean) => { if (on) this.classList.add(c); else this.classList.remove(c) },
    contains: (c: string) => this.className.split(/\s+/).includes(c),
  }
  constructor(public tag: string) { this.tagName = tag.toUpperCase() }
  get textContent(): string { return this.contentText }
  set textContent(v: string) { this.contentText = String(v); this.text = String(v) }
  append(...k: (El | string)[]) { for (const x of k) { if (typeof x === 'string') this.text += x; else { x.parentNode = this; this.children.push(x) } } }
  replaceChildren(...k: (El | string)[]) { this.children = []; this.text = ''; this.append(...k) }
  addEventListener(n: string, f: (ev?: any) => void) { (this.listeners[n] ??= []).push(f) }
  setAttribute(k: string, v: string) { this.attrs[k] = String(v); if (k === 'value') this.value = String(v) }
  removeAttribute(k: string) { delete this.attrs[k] }
  getAttribute(k: string) { return this.attrs[k] ?? null }
  focus() {}
  remove() {}
  fire(n: string, ev?: any) { for (const f of this.listeners[n] ?? []) f(ev ?? { preventDefault() {} }) }
  insertBefore(a: El, b?: El) { const i = b ? this.children.indexOf(b) : -1; if (i >= 0) this.children.splice(i, 0, a); else this.children.push(a) }
  querySelector(sel: string): El | null {
    if (sel.startsWith('.') && !/[:\[ ]/.test(sel)) { const c = sel.slice(1); return this.all().find((e) => e !== this && e.className.split(' ').includes(c)) ?? null }
    return null
  }
  closest() { return null }
  all(): El[] { return [this, ...this.children.flatMap((c) => c.all())] }
  get content(): string { return this.text + this.contentText + this.children.map((c) => c.content).join(' ') }
  parentNode: El | undefined
}

const g = globalThis as any
let app = new El('div')
let vaults: any[] = []
let itemRows: any[] = []
let sessionStore: Record<string, any> = {}
let created: any[] = []

const mk = () => {
  sessionStore = {}
  created = []
  app = new El('div')
  g.HTMLInputElement = class {}
  g.document = {
    getElementById: () => app,
    createElement: (t: string) => new El(t),
    createElementNS: (_n: string, t: string) => new El(t),
    body: new El('body'),
    documentElement: new El('html'),
    addEventListener() {},
  }
  g.chrome = {
    storage: {
      local: { get: async () => ({}), set: async () => {}, remove: async () => {} },
      session: { get: async (k: string) => (k in sessionStore ? { [k]: sessionStore[k] } : {}), set: async (o: any) => void Object.assign(sessionStore, o), remove: async (k: string) => void delete sessionStore[k] },
    },
    tabs: { query: async () => [] },
    runtime: {
      id: 'me',
      onMessage: { addListener: () => undefined },
      sendMessage: async (m: { op: string; args?: any[] }) => {
        if (m.op === 'state') return { ok: true, value: 'unlocked' }
        if (m.op === 'email') return { ok: true, value: 'ada@example.com' }
        if (m.op === 'plan') return { ok: true, value: { state: 'full' } }
        if (m.op === 'lockInfo') return { ok: true, value: { pin: false, passkey: false, attempts: 0, waitUntilMs: 0, sessionEnded: false } }
        if (m.op === 'vaults') return { ok: true, value: vaults }
        if (m.op === 'items') return { ok: true, value: itemRows }
        if (m.op === 'lastUsed') return { ok: true, value: {} }
        if (m.op === 'createItem') { created.push(m.args); return { ok: true, value: 'new-id' } }
        if (m.op === 'saveItem') { created.push(m.args); return { ok: true } }
        return { ok: true, value: undefined }
      },
    },
  }
}
const tick = () => new Promise((r) => setTimeout(r, 50))

const openEditor = async (tag: string) => {
  mk()
  vaults = [{ id: 'v1', role: 'owner', name: 'Personal', revision: 1, icon: '' }]
  itemRows = []
  // @ts-ignore query string gives a fresh module instance
  await import('../src/popup.ts?' + tag)
  await tick()
  const { editScreen } = await import('../src/popup/edit.ts')
  editScreen('v1', undefined, 'login', () => undefined)
  await tick()
  const title = app.all().find((e) => e.className.split(' ').includes('pe-title'))!
  title.value = 'Example'
  title.fire('input')
  // open the Add field
  const addBtn = app.all().find((e) => e.tag === 'button' && e.className.split(' ').includes('ed-add'))!
  addBtn.fire('click')
  await tick()
  const form = app.all().find((e) => e.tag === 'form')!
  const siteIn = app.all().find((e) => e.className.split(' ').includes('ed-site-in'))!
  return { form, siteIn }
}

test('P59: Save with a good website typed but not added saves it with the item, once', async () => {
  const { form, siteIn } = await openEditor('p59a')
  siteIn.value = 'example.com'
  form.fire('submit')
  await tick()
  expect(created.length).toBe(1)
  const item = created[0][1]
  expect(item.urls).toContain('https://example.com')
})

test('P59: Save with a bad website typed but not added shows the sentence and saves nothing', async () => {
  const { form, siteIn } = await openEditor('p59b')
  siteIn.value = 'not a site'
  form.fire('submit')
  await tick()
  expect(created.length).toBe(0)
  expect(app.content).toContain('Enter a website like example.com')
})
