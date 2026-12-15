import { expect, test } from 'bun:test'

// A small DOM: tag, classes, attributes, text, children, parent links and click dispatch with bubbling.
class N {
  attrs: Record<string, string> = {}; kids: (N | string)[] = []; parent?: N; style: Record<string, string> = {}; id = ''; value = ''
  handlers: Record<string, ((e: any) => void)[]> = {}
  constructor(public tag = '') {}
  get className() { return this.attrs.class ?? '' } set className(v: string) { this.attrs.class = v }
  get classList() { const s = this; return {
    add: (c: string) => { if (!s.has(c)) s.className = (s.className + ' ' + c).trim() },
    remove: (c: string) => { s.className = s.className.split(' ').filter((x) => x && x !== c).join(' ') },
    contains: (c: string) => s.has(c) } }
  has(c: string) { return this.className.split(' ').includes(c) }
  get hidden() { return 'hidden' in this.attrs } set hidden(v: boolean) { if (v) this.attrs.hidden = ''; else delete this.attrs.hidden }
  set title(v: string) { this.attrs.title = v }
  set textContent(v: string) { this.kids = [v] }
  get textContent(): string { return this.kids.map((k) => (typeof k === 'string' ? k : k.textContent)).join('') }
  setAttribute(k: string, v: string) { this.attrs[k] = v } getAttribute(k: string) { return this.attrs[k] ?? null } removeAttribute(k: string) { delete this.attrs[k] }
  append(...k: (N | string)[]) { for (const x of k) { if (typeof x !== 'string') x.parent = this; this.kids.push(x) } }
  replaceChildren(...k: (N | string)[]) { this.kids = []; this.append(...k) }
  addEventListener(t: string, f: (e: any) => void) { (this.handlers[t] ??= []).push(f) }
  closest(sel: string): N | null {
    const tags = sel.split(',').map((s) => s.trim())
    for (let n: N | undefined = this; n; n = n.parent) if (tags.includes(n.tag)) return n
    return null
  }
  find(pred: (n: N) => boolean, out: N[] = []): N[] { if (pred(this)) out.push(this); for (const k of this.kids) if (typeof k !== 'string') k.find(pred, out); return out }
  click() {
    const e = { target: this, stopped: false, stopPropagation() { this.stopped = true } }
    for (let n: N | undefined = this; n && !e.stopped; n = n.parent) for (const f of n.handlers.click ?? []) f(e)
  }
}
;(globalThis as any).document = { createElement: (t: string) => new N(t), createElementNS: (_: string, t: string) => new N(t), createTextNode: (s: string) => s }
const { copyField, editField } = await import('../src/app/ui.ts')
const { readablePassword } = await import('../src/app/pwtext.ts')

const root = (n: unknown) => n as N
const byClass = (n: N, c: string) => n.find((x) => x.has(c))[0]!
const flush = () => new Promise((r) => setTimeout(r, 0))

test('a click anywhere on the field copies and shows Copied in place', async () => {
  let copied = 0
  const f = root(copyField({ icon: 'user', label: 'Username', value: 'guus@beebeeb.io', onCopy: async () => void copied++ }))
  const chip = byClass(f, 'cf-chip')
  expect(chip.hidden).toBe(true)
  byClass(f, 'vl').click(); await flush()
  expect(copied).toBe(1); expect(f.has('copied')).toBe(true); expect(chip.hidden).toBe(false)
  byClass(f, 'cf-btn').click(); await flush()
  expect(copied).toBe(2) // the copy icon copies too, once
})

test('a failed copy shows no Copied', async () => {
  const f = root(copyField({ icon: 'user', label: 'U', value: 'x', onCopy: async () => { throw new Error('denied') } }))
  f.click(); await flush()
  expect(f.has('copied')).toBe(false)
})

test('a secret is masked, the eye reveals it with coloured digits and symbols, a click still copies the real value', async () => {
  const seen: string[] = []
  const f = root(copyField({ icon: 'key', label: 'Password', value: 'kX7#mQ4-v', secret: true, onCopy: async () => void seen.push('c') }))
  const vl = byClass(f, 'vl')
  expect(vl.textContent).not.toContain('kX7'); expect(vl.has('dots')).toBe(true)
  const eye = byClass(f, 'cf-eye')
  eye.click(); await flush()
  expect(seen).toEqual([]) // the eye does not copy
  expect(vl.textContent).toBe('kX7#mQ4-v')
  expect(vl.find((n) => n.has('pw-d')).map((n) => n.textContent)).toEqual(['7', '4'])
  expect(vl.find((n) => n.has('pw-s')).map((n) => n.textContent)).toEqual(['#', '-'])
  vl.click(); await flush()
  expect(seen).toEqual(['c'])
  eye.click(); expect(vl.textContent).not.toContain('kX7')
})

test('readablePassword keeps letters plain and never builds markup', () => {
  const p = root(readablePassword('<b>1'))
  expect(p.textContent).toBe('<b>1')
  expect(p.find((n) => n.tag === 'b').length).toBe(0)
})

test('editField shows a copy icon only while it holds a value, a click on the field focuses the input', () => {
  const input = new N('input') as any
  let focused = 0; input.focus = () => focused++
  const f = root(editField({ icon: 'user', label: 'Email', input, onCopy: async () => undefined }))
  const cp = byClass(f, 'cf-btn')
  expect(cp.hidden).toBe(true)
  input.value = 'a@b.c'; for (const fn of input.handlers.input ?? []) fn({})
  expect(cp.hidden).toBe(false)
  f.click(); expect(focused).toBe(1)
})
