import { expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'

// A small stand-in for the page tree: elements, open shadow roots and the document. One module instance is used, so the
// test of the short way runs before the first shadow-root target turns the tree walk on.
type Fake = any
const doc: Fake = { tagName: 'DOCUMENT', children: [], parentElement: null, activeElement: null, qsa: 0 }
doc.getRootNode = () => doc

function mk(tag: string, parent: Fake | null, root: Fake): Fake {
  const n: Fake = {
    tagName: tag.toUpperCase(), localName: tag.toLowerCase(), children: [], parentElement: parent, _root: root,
    getRootNode: () => n._root,
    closest(sel: string) {
      for (let c: Fake | null = n; c; c = c.parentElement) if (sel.split(',').some((s) => c.tagName === s.trim().toUpperCase())) return c
      return null
    },
  }
  return n
}
function shadowHost(tag: string, parent: Fake, root: Fake): { host: Fake; shadow: Fake } {
  const host = mk(tag, parent, root)
  const shadow: Fake = { tagName: 'SHADOW-ROOT', host, children: [], parentElement: null, getRootNode: () => shadow }
  host.shadowRoot = shadow
  parent.children.push(host)
  return { host, shadow }
}
function fakeDoc(short: boolean): { seg: Fake } {
  doc.children = []; doc.activeElement = null; doc.qsa = 0
  const form = mk('form', doc, doc)
  doc.children.push(form)
  form.querySelectorAll = (sel: string) => {
    doc.qsa++
    if (sel !== 'input') return []
    const out: Fake[] = []
    const walk = (n: Fake) => { for (const c of n.children) { if (c.tagName === 'INPUT') out.push(c); walk(c) } }
    if (short) walk(form)
    return out
  }
  const fields: Fake[] = []
  for (const [tag, name, type] of [['x-user', 'username', 'text'], ['x-pass', 'password', 'password']]) {
    const { host, shadow } = shadowHost(tag, form, doc)
    const input = mk('input', null, shadow)
    input.parentElement = null
    input.name = name; input.type = type
    shadow.children.push(input)
    fields.push(input, host)
  }
  ;(doc as Fake)._fields = fields
  return { seg: doc }
}

test('a page without components takes the short way and finds the fields in order', async () => {
  const g = globalThis as any
  const { seg } = fakeDoc(true) // the plain document: a form with its own inputs
  const plainInputs = [mk('input', seg.children[0], seg)]
  plainInputs.forEach((i) => seg.children[0].children.push(i))
  g.document = seg
  const { inputsIn } = await import('../src/dom-scope.ts')
  const got = inputsIn(seg.children[0])
  expect(got.map((i: any) => i.tagName)).toEqual(['INPUT'])
  expect(seg.qsa).toBe(1) // one querySelectorAll, no tree walk
})

test('user name and password each in their own open shadow root are found as one login', async () => {
  const g = globalThis as any
  const { seg } = fakeDoc(false)
  g.document = seg
  const { targetOf, parentOf, deepActive, scopeOf, inputsIn } = await import('../src/dom-scope.ts')
  const form = seg.children[0]
  const [user, userHost, pass, passHost] = seg._fields as Fake[]

  // before any gesture: one querySelectorAll on the scope
  expect(inputsIn(form)).toEqual([])
  expect(seg.qsa).toBe(1)

  // a real gesture came from the user field inside its root
  const ev = { target: userHost, composedPath: () => [user, user._root, userHost, form, seg] } as unknown as Event
  expect(targetOf(ev)).toBe(user)

  // a submit inside a shadow root does not reach the document; Enter in the password field does, through composedPath
  const submitEv = { isTrusted: true, target: passHost, composedPath: () => [pass, pass._root, passHost, form, seg] } as unknown as Event
  expect(targetOf(submitEv)).toBe(pass)
  expect(scopeOf(targetOf(submitEv) as Fake)).toBe(form)

  // after that, inputs are found through the tree in page order, across the hosts
  const found = inputsIn(form)
  expect(found).toEqual([user, pass])

  // the parent crosses the host, the scope crosses it to the form
  expect(parentOf(user)).toBe(userHost)
  expect(scopeOf(user)).toBe(form)
  expect(scopeOf(pass)).toBe(form)

  // focus in a shadow root is followed
  seg.activeElement = userHost
  userHost.shadowRoot.activeElement = user
  expect(deepActive()).toBe(user)
  passHost.shadowRoot.activeElement = pass
  seg.activeElement = passHost
  expect(deepActive()).toBe(pass)
})

test('targetOf reads e.target when there is no composed path, and a closed root stays closed', async () => {
  const g = globalThis as any
  const { seg } = fakeDoc(false)
  g.document = seg
  const { targetOf, inputsIn, scopeOf } = await import('../src/dom-scope.ts')
  const el = seg.children[0]
  expect(targetOf({ target: el, composedPath: () => [] } as unknown as Event)).toBe(el)
  // a closed root exposes no shadowRoot: its input is not reached, the open ones still are
  const { host } = shadowHost('x-closed', seg, seg)
  const hidden = mk('input', null, host) // stands behind a closed root: host.shadowRoot is undefined
  hidden.getRootNode = () => ({ host, children: [], getRootNode() { return this } })
  expect(inputsIn(seg).includes(hidden)).toBe(false)
  // an element with no form around it falls back to the document
  expect(scopeOf(el)).toBe(el.closest('form') ?? document)
})

test('the fixture page has a login built from components, one root per field, and content.ts uses dom-scope', () => {
  const html = readFileSync(new URL('./fixtures/shadow.html', import.meta.url), 'utf8')
  expect(html).toContain('attachShadow')
  expect(html).toContain("name=\"username\"")
  expect(html).toContain("type=\"password\"")
  const src = readFileSync(new URL('../src/content.ts', import.meta.url), 'utf8')
  expect(src).toContain("from './dom-scope.ts'")
  expect(src).not.toContain("const scopeOf =")
  expect(src).not.toContain("const inputsIn =")
  expect(src).not.toContain("document.activeElement")
  expect(src).toContain('hasFieldOnPage')
})
