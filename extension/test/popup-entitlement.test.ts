import { expect, test } from 'bun:test'

// A tiny DOM: just what popup.ts's h()/show() touch on the not-enabled path.
class El {
  children: El[] = []
  listeners: Record<string, (ev?: any) => void> = {}
  attrs: Record<string, string> = {}
  className = ''
  style: Record<string, string> = {}
  text = ''
  constructor(public tag: string) {}
  append(...k: (El | string)[]) { for (const x of k) { if (typeof x === 'string') this.text += x; else this.children.push(x) } }
  replaceChildren(...k: (El | string)[]) { this.children = []; this.text = ''; this.append(...k) }
  addEventListener(n: string, f: (ev?: any) => void) { this.listeners[n] = f }
  setAttribute(k: string, v: string) { this.attrs[k] = v }
  removeAttribute(k: string) { delete this.attrs[k] }
  remove() {}
  all(): El[] { return [this, ...this.children.flatMap((c) => c.all())] }
  get content(): string { return this.text + this.children.map((c) => c.content).join(' ') }
}

const app = new El('div')
const g = globalThis as any
g.document = { getElementById: () => app, createElement: (t: string) => new El(t), body: new El('body') }

let state = 'not-enabled'
const calls: string[] = []
g.chrome = {
  runtime: {
    sendMessage: async (m: { op: string }) => {
      calls.push(m.op)
      if (m.op === 'state') return { ok: true, value: state }
      if (m.op === 'email') return { ok: true, value: 'ada@example.com' }
      if (m.op === 'signOut') { state = 'signed-out'; return { ok: true, value: undefined } }
      return { ok: true, value: undefined }
    },
  },
}
const tick = () => new Promise((r) => setTimeout(r, 20))
const button = (label: string) => app.all().find((e) => e.tag === 'button' && e.content === label)

test('not-enabled state: view, Check again re-renders, Sign out signs out', async () => {
  await import('../src/popup.ts')
  await tick()
  const text = app.content
  expect(text).toContain("Pass isn't enabled for your account yet")
  expect(text).toContain('Beta')
  expect(text).toContain('ada@example.com')
  const check = button('Check again')
  const out = button('Sign out')
  expect(check).toBeDefined()
  expect(out).toBeDefined()

  const before = calls.filter((c) => c === 'state').length
  check!.listeners.click!()
  await tick()
  expect(calls.filter((c) => c === 'state').length).toBe(before + 1)

  out!.listeners.click!()
  await tick()
  expect(calls).toContain('signOut')
  expect(app.content).toContain('Sign in')
  expect(app.content).toContain('Beta')
})
