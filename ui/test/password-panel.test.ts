import { expect, test } from 'bun:test'
import { passwordPanel, takePasswordNotice } from '../src/app/password.ts'
import type { Ctx } from '../src/app/ctx.ts'

// A small DOM with events: enough for the panel's inputs, buttons, form and error boxes.
class E {
  className = ''; textContent = ''; innerHTML = ''; children: any[] = []; attrs: Record<string, string> = {}; listeners: Record<string, ((e: any) => void)[]> = {}
  value = ''; hidden = false; disabled = false; checked = false; title = ''; id = ''; isConnected = false; dataset: Record<string, string> = {}
  constructor(public tag = '') {}
  get type() { return this.attrs.type ?? '' }
  set type(v: string) { this.attrs.type = v }
  get classList() { const s = this; return { add: (c: string) => { if (!s.has(c)) s.className += ' ' + c }, remove: (c: string) => { s.className = s.className.split(' ').filter((x) => x !== c).join(' ') }, toggle: (c: string, on?: boolean) => { const w = on ?? !s.has(c); s.classList[w ? 'add' : 'remove'](c) } } }
  has(c: string) { return this.className.split(' ').includes(c) }
  get content() { return { firstChild: new E() } }
  append(...k: any[]) { this.children.push(...k) }
  prepend(...k: any[]) { this.children.unshift(...k) }
  replaceChildren(...k: any[]) { this.children = k }
  setAttribute(k: string, v: string) { this.attrs[k] = v; if (k === 'id') this.id = v }
  removeAttribute(k: string) { delete this.attrs[k] }
  getAttribute(k: string) { return this.attrs[k] ?? null }
  addEventListener(n: string, f: (e: any) => void) { (this.listeners[n] ??= []).push(f) }
  removeEventListener() {}
  focus() {}
  closest() { return null }
  querySelector(sel: string): E | null { return all(this).find((n) => sel.startsWith('.') ? n.has(sel.slice(1)) : n.tag === sel) ?? null }
  fire(n: string) { const ev = { target: this, preventDefault() {}, stopPropagation() {} }; for (const f of this.listeners[n] ?? []) f(ev) }
  text(): string { return this.textContent + this.children.map((c) => (typeof c === 'string' ? c : c.text())).join(' ') }
}
const all = (n: E, out: E[] = []): E[] => { for (const c of n.children) if (typeof c !== 'string') { out.push(c); all(c, out) } return out }
const byId = (r: E, id: string) => all(r).find((n) => n.attrs.id === id)!
const errs = (r: E) => all(r).filter((n) => n.has('pw-err'))

function setup(change: (c: string, n: string, o: boolean) => Promise<boolean | void>, online = true) {
  ;(globalThis as any).document = { createElement: (t: string) => new E(t), createElementNS: (_: string, t: string) => new E(t), createTextNode: (s: string) => s, addEventListener() {}, removeEventListener() {} }
  ;(globalThis as any).window = { addEventListener() {}, removeEventListener() {} }
  const calls: unknown[][] = []
  const gone: unknown[] = []
  const ctx = { pass: { online: async () => online, strength: async () => ({ score: 3, bits: 80 }), generate: async () => 'x', signUpMinLength: () => 8,
    changePassword: async (c: string, n: string, o: boolean) => { calls.push([c, n, o]); return change(c, n, o) } }, go: (p: unknown) => gone.push(p), fail: (e: unknown) => String(e), opts: {} } as unknown as Ctx
  const root = passwordPanel(ctx) as unknown as E
  root.isConnected = true
  const form = all(root).find((n) => n.tag === 'form')!
  const fill = (c: string, n: string, r: string) => { byId(root, 'pw-cur').value = c; byId(root, 'pw-new').value = n; byId(root, 'pw-rep').value = r }
  const flush = () => new Promise((r) => setTimeout(r, 20))
  return { root, form, fill, calls, gone, flush }
}
const shown = (r: E) => errs(r).filter((e) => !e.hidden).map((e) => e.textContent)

test('a wrong current password shows on its field and changes nothing', async () => {
  const s = setup(async () => { throw new Error('auth: wrong_password') })
  s.fill('old-password', 'a-new-password', 'a-new-password')
  s.form.fire('submit'); await s.flush()
  expect(shown(s.root)).toEqual(["That isn't your current password. Nothing was changed."])
  expect(s.gone).toEqual([])
  expect(byId(s.root, 'pw-cur').value).toBe('old-password')
})

test('core codes land on the field they belong to', async () => {
  for (const [code, field] of [['password_breached', 1], ['same_password', 1], ['weak_password', 1], ['rate_limited', 0]] as const) {
    const s = setup(async () => { throw new Error('auth: ' + code) })
    s.fill('old-password', 'a-new-password', 'a-new-password')
    s.form.fire('submit'); await s.flush()
    const boxes = errs(s.root)
    expect(boxes[field]!.hidden).toBe(false)
  }
})

test('too short, same as current and no match stop before any call', async () => {
  const s = setup(async () => {})
  s.fill('old-password', 'short', 'short'); s.form.fire('submit'); await s.flush()
  expect(shown(s.root)[0]).toContain('at least 8')
  s.fill('old-password', 'old-password', 'old-password'); s.form.fire('submit'); await s.flush()
  expect(shown(s.root)).toEqual(['The new password is the same as the current one.'])
  s.fill('old-password', 'a-new-password', 'a-new-passwore'); s.form.fire('submit'); await s.flush()
  expect(shown(s.root)).toEqual(["The two new passwords don't match."])
  expect(s.calls).toEqual([])
})

test('a second submit while it runs does nothing; success wipes the fields and goes back with the notice', async () => {
  let release!: () => void
  const s = setup(() => new Promise<void>((r) => { release = r }))
  s.fill('old-password', 'a-new-password', 'a-new-password')
  s.form.fire('submit'); s.form.fire('submit'); await s.flush()
  expect(s.calls).toEqual([['old-password', 'a-new-password', true]])
  const go = all(s.root).find((n) => n.has('pw-go'))!
  expect(go.disabled).toBe(true)
  release(); await s.flush()
  expect(byId(s.root, 'pw-cur').value + byId(s.root, 'pw-new').value + byId(s.root, 'pw-rep').value).toBe('')
  expect(s.gone).toEqual([{ k: 'account', tab: 'account' }])
  expect(takePasswordNotice()?.done).toContain('Password changed')
  expect(takePasswordNotice()).toBeUndefined()
})

test('the notice says what happened to the other devices; without an answer, what was asked for', async () => {
  for (const [ended, line] of [[false, 'stay signed in'], [true, 'your 12 words'], [undefined, 'your 12 words']] as const) {
    const s = setup(async () => ended)
    s.fill('old-password', 'a-new-password', 'a-new-password')
    s.form.fire('submit'); await s.flush()
    expect(takePasswordNotice()?.done).toContain(line)
  }
})

test('offline turns the button off and says why; a panel taken off the page is wiped', async () => {
  const s = setup(async () => {}, false)
  await s.flush()
  expect(all(s.root).find((n) => n.has('pw-go'))!.disabled).toBe(true)
  expect(all(s.root).find((n) => n.has('pw-offline'))!.hidden).toBe(false)
  s.fill('a', 'b', 'c')
  s.root.isConnected = false
  await new Promise((r) => setTimeout(r, 400))
  expect(byId(s.root, 'pw-cur').value + byId(s.root, 'pw-new').value + byId(s.root, 'pw-rep').value).toBe('')
})
