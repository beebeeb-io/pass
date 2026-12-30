import { expect, test } from 'bun:test'
import type { ItemRow, Vault } from '../src/pass.ts'
import type { Ctx } from '../src/app/ctx.ts'

// A small DOM: tag, classes, attributes, text, children, parent links, find and remove. Enough for the list panel and the sidebar.
class E {
  attrs: Record<string, string> = {}; kids: (E | string)[] = []; parent?: E; style: Record<string, any> = {}; id = ''; value = ''
  handlers: Record<string, ((e: any) => void)[]> = {}; removed = 0
  constructor(public tag = '') {}
  get className() { return this.attrs.class ?? '' } set className(v: string) { this.attrs.class = v }
  get classList() { const s = this; return {
    add: (c: string) => { if (!s.has(c)) s.className = (s.className + ' ' + c).trim() },
    remove: (c: string) => { s.className = s.className.split(' ').filter((x) => x && x !== c).join(' ') },
    toggle: (c: string, on?: boolean) => { const w = on ?? !s.has(c); if (w) s.classList.add(c); else s.classList.remove(c) },
    contains: (c: string) => s.has(c) } }
  has(c: string) { return this.className.split(' ').includes(c) }
  get hidden() { return 'hidden' in this.attrs } set hidden(v: boolean) { if (v) this.attrs.hidden = ''; else delete this.attrs.hidden }
  set title(v: string) { this.attrs.title = v }
  set textContent(v: string) { this.kids = [String(v)] }
  get textContent(): string { return this.kids.map((k) => (typeof k === 'string' ? k : k.textContent)).join('') }
  get isConnected(): boolean { for (let n: E | undefined = this; n; n = n.parent) if ((n as any).connected) return true; return false }
  get parentElement(): E | undefined { return this.parent }
  get dataset(): Record<string, string> { const d: Record<string, string> = {}; for (const [k, v] of Object.entries(this.attrs)) if (k.startsWith('data-')) d[k.slice(5).replace(/-(\w)/g, (_, c) => c.toUpperCase())] = v; return d }
  setAttribute(k: string, v: string) { this.attrs[k] = v; if (k === 'id') this.id = v }
  getAttribute(k: string) { return this.attrs[k] ?? null }
  removeAttribute(k: string) { delete this.attrs[k] }
  append(...k: (E | string)[]) { for (const x of k) { if (typeof x !== 'string') x.parent = this; this.kids.push(x) } }
  replaceChildren(...k: (E | string)[]) { for (const x of this.kids) if (typeof x !== 'string') x.parent = undefined; this.kids = []; this.append(...k) }
  remove() { this.removed++; if (this.parent) this.parent.kids = this.parent.kids.filter((x) => x !== this); this.parent = undefined }
  addEventListener(t: string, f: (e: any) => void) { (this.handlers[t] ??= []).push(f) }
  removeEventListener(t: string, f: (e: any) => void) { const a = this.handlers[t]; if (a) this.handlers[t] = a.filter((x) => x !== f) }
  focus() {}
  closest() { return null }
  contains(n: E | null | undefined) { for (let p = n; p; p = p.parent) if (p === this) return true; return false }
  getBoundingClientRect() { return { top: 0, left: 0, bottom: 0, right: 0, width: 0, height: 0 } }
  find(p: (n: E) => boolean, out: E[] = []): E[] { if (p(this)) out.push(this); for (const k of this.kids) if (typeof k !== 'string') k.find(p, out); return out }
  all(): E[] { return this.find(() => true) }
  querySelectorAll(sel: string): E[] {
    if (sel === '.cnt[data-vault]') return this.find((n) => n !== this && n.has('cnt') && 'data-vault' in n.attrs)
    if (sel.startsWith('.')) { const parts = sel.split('.').filter(Boolean); return this.find((n) => n !== this && parts.every((c) => n.has(c))) }
    return this.find((n) => n !== this && n.tag === sel)
  }
  querySelector(sel: string): E | null { return this.querySelectorAll(sel)[0] ?? null }
}

let page: E
let body: E
const doc = {
  createElement: (t: string) => new E(t),
  createElementNS: (_: string, t: string) => new E(t),
  createTextNode: (s: string) => s,
  querySelector: (sel: string) => sel === '.cnt[data-vault]' ? page.querySelector(sel) : body.querySelector(sel),
  querySelectorAll: (sel: string) => page.querySelectorAll(sel),
  addEventListener() {}, removeEventListener() {}, hasFocus: () => true,
  body: undefined as unknown as E, documentElement: new E('html'), scrollingElement: undefined as unknown as E,
}
body = new E('body'); doc.body = body; doc.scrollingElement = body
const win = { addEventListener() {}, removeEventListener() {}, innerWidth: 1200, innerHeight: 900, scrollY: 0 }
;(globalThis as any).document = doc
;(globalThis as any).window = win
;(globalThis as any).navigator = { platform: 'Linux', clipboard: { writeText: async () => undefined } }
;(globalThis as any).getComputedStyle = () => ({ overflowY: 'auto', getPropertyValue: () => '' })
;(globalThis as any).requestAnimationFrame = undefined
;(globalThis as any).fetch = async () => new Response(null, { status: 204 })
;(globalThis as any).localStorage = { getItem: () => '0', setItem() {} }

const { itemList } = await import('../src/app/itemlist.ts')
const { vaultNav, invalidateCounts } = await import('../src/app/vaults.ts')

let n = 0
const row = (title: string, o: Partial<ItemRow['item']> = {}): ItemRow => ({ id: 'i' + ++n, revision: 1,
  item: { type: 'login', title, urls: [], notes: '', created: 1, updated: 1, fields: [], ...o } })
const vaults: Vault[] = [
  { id: 'v1', name: 'Mine', role: 'owner' }, { id: 'v2', name: 'Other', role: 'owner' }, { id: 'v3', name: 'Third', role: 'owner' },
] as Vault[]
const flush = (ms = 0) => new Promise((r) => setTimeout(r, ms))

function makeCtx(rows: ItemRow[]) {
  const shared: unknown[][] = []
  const itemCalls: string[] = []
  const ctx: Ctx = {
    pass: {
      sharedItems: async (...a: unknown[]) => { shared.push(a); return [{ itemId: 'shared1', vaultId: 'v1', from: 'ann@example.org' }] },
      items: async (id: string) => { itemCalls.push(id); return id === 'v2' ? [row('a'), row('b'), row('c')] : [row('x')] },
      recordUse: async () => undefined,
    } as unknown as Ctx['pass'],
    opts: {} as Ctx['opts'], vaults, vault: vaults[0]!, rows, sel: undefined, filter: {},
    listed: true, load: async () => undefined, reloadVaults: async () => undefined, setVault: async () => undefined,
    drawAll() {}, go() {}, select() {}, fail: (e) => String(e), render: async () => undefined,
  }
  return { ctx, shared, itemCalls }
}

test('ten updates ask sharedItems once', async () => {
  const rows = [row('Alpha'), row('Beta'), row('Gamma')]
  const { ctx, shared } = makeCtx(rows)
  const lv = itemList(ctx, {})
  page = lv.el as unknown as E
  ;(page as any).connected = true
  const el = lv.el
  expect(el).toBeDefined()
  for (let i = 1; i <= 10; i++) lv.update({ q: 'a'.repeat(i % 4 + 1) })
  await flush(10)
  expect(shared.length).toBe(1)
  expect(shared[0]).toEqual([true])
  lv.dispose()
})

test('select moves the mark and draws no row again', async () => {
  const rows = [row('Alpha'), row('Beta'), row('Gamma')]
  const { ctx } = makeCtx(rows)
  const lv = itemList(ctx, {})
  page = lv.el as unknown as E
  ;(page as any).connected = true
  await flush(10)
  const rowsInPage = () => page.querySelectorAll('.il-row')
  const marked = () => rowsInPage().filter((r) => r.has('sel')).map((r) => r.attrs['data-id'])
  expect(rowsInPage().length).toBeGreaterThan(0)
  const before = rowsInPage()
  expect(marked()).toEqual([])
  ctx.sel = rows[1]!.id
  lv.select()
  expect(marked()).toEqual([rows[1]!.id])
  expect(rowsInPage()).toEqual(before) // the same row nodes: none drawn again
  ctx.sel = rows[2]!.id
  lv.select()
  expect(marked()).toEqual([rows[2]!.id])
  expect(rowsInPage()).toEqual(before)
  lv.dispose()
})

test('a list that comes back after a search without a match follows the scroll', async () => {
  const { ctx } = makeCtx(Array.from({ length: 200 }, (_, i) => row('Login ' + i)))
  const lv = itemList(ctx, {})
  page = lv.el as unknown as E
  ;(page as any).connected = true
  const ids = () => page.querySelectorAll('.il-row').map((r) => r.attrs['data-id'])
  lv.update({ q: 'login' })
  await flush(60)
  lv.update({ q: 'zzzz' })
  expect(ids()).toEqual([])
  lv.update({ q: 'login' })
  await flush(60)
  const top = ids()
  expect(top.length).toBeGreaterThan(0)
  const vl = page.querySelector('.vl')!
  vl.getBoundingClientRect = () => ({ top: -4000, left: 0, bottom: 0, right: 0, width: 0, height: 0 })
  for (const f of vl.parent!.handlers.scroll ?? []) f({})
  await flush(60)
  expect(ids().length).toBeGreaterThan(0)
  expect(ids()).not.toContain(top[0])
  lv.dispose()
})

test('an old count is asked once after the timer', async () => {
  const { ctx, itemCalls } = makeCtx([])
  page = new E('div'); (page as any).connected = true
  const show = (navRows: Node[]) => { page.replaceChildren(...(navRows as unknown as E[])); return page }
  show(vaultNav(ctx) as unknown as Node[]) // v2 and v3 have no count yet: asked at once
  await flush(10)
  expect(itemCalls.filter((x) => x === 'v2').length).toBe(1)
  const first = itemCalls.filter((x) => x === 'v2').length
  itemCalls.length = 0
  invalidateCounts(['v2'])
  show(vaultNav(ctx) as unknown as Node[]) // old number stays in view, nothing asked yet
  await flush(10)
  const cnt = page.querySelectorAll('.cnt[data-vault]').find((e) => e.attrs['data-vault'] === 'v2')!
  expect(cnt.textContent).toBe('3')
  expect(itemCalls).toEqual([])
  // nothing in the page: the timer does nothing
  const saved = page; page = new E('div')
  await flush(3150)
  expect(itemCalls).toEqual([])
  page = saved
  show(vaultNav(ctx) as unknown as Node[])
  await flush(3150)
  expect(itemCalls).toEqual(['v2'])
  expect(first).toBe(1)
  await flush(10)
  expect(page.querySelectorAll('.cnt[data-vault]').find((e) => e.attrs['data-vault'] === 'v2')!.textContent).toBe('3')
}, 15000)
