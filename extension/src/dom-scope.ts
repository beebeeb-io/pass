// Where the fields of a page stand when the page is built of components: an input can sit in an open shadow root,
// often one root per field. A gesture's composedPath reaches it; parentElement does not cross the host.
// Closed shadow roots stay closed: nothing here goes into one.

let sawShadow = false

/** From now on inputs are looked for through the tree: an explicit fill from the extension, without a gesture on the page. */
export const lookInside = (): void => { sawShadow = true }
export const seesShadow = (): boolean => sawShadow

/** The event's target, through its composed path. From the first gesture whose target stands in a shadow root on, inputs are looked for through the tree. */
export function targetOf(e: Event): EventTarget | null {
  const t = (e.composedPath?.()[0] ?? e.target) as Node | null
  if (!sawShadow && t && typeof t.getRootNode === 'function') {
    const root = t.getRootNode() as unknown as { host?: Element } | null
    if (root && typeof root === 'object' && 'host' in root && root.host) sawShadow = true
  }
  return t
}

/** The parent element, or the host of the shadow root the element stands in. */
export function parentOf(n: Element): Element | null {
  if (n.parentElement) return n.parentElement
  const root = n.getRootNode?.() as unknown as { host?: Element } | null
  return root && typeof root === 'object' && 'host' in root && root.host ? root.host : null
}

/** The focused element, followed into open shadow roots. */
export function deepActive(): Element | null {
  let a: Element | null = document.activeElement
  while (a?.shadowRoot?.activeElement) a = a.shadowRoot.activeElement
  return a
}

/** The form around the element, also when it stands outside its shadow root; else the document. */
export function scopeOf(el: HTMLElement): ParentNode {
  let n: Element | null = el
  while (n) {
    const form = n.closest?.('form')
    if (form) return form
    n = parentOf(n)
  }
  return document
}

const MAX_ELEMS = 6000
const MAX_DEPTH = 8
let memo: Map<ParentNode, HTMLInputElement[]> | undefined // one walk per scope and per task

/** Every input in the scope, in the order of the page. Without a shadow-root gesture this is one querySelectorAll. */
export function inputsIn(scope: ParentNode): HTMLInputElement[] {
  if (!sawShadow) return [...scope.querySelectorAll('input')] as HTMLInputElement[]
  const known = memo?.get(scope)
  if (known) return known.slice()
  const out: HTMLInputElement[] = []
  let seen = 0
  const walk = (root: ParentNode, depth: number) => {
    if (seen >= MAX_ELEMS) return
    const kids = (root as Element | ShadowRoot | Document).children as HTMLCollection | undefined
    if (!kids) return
    for (let i = 0; i < kids.length && seen < MAX_ELEMS; i++) {
      const el = kids[i]
      seen++
      if (el.tagName === 'INPUT') out.push(el as HTMLInputElement)
      if (el.shadowRoot && depth < MAX_DEPTH) walk(el.shadowRoot, depth + 1)
      walk(el, depth)
    }
  }
  walk(scope, 0)
  if (seen >= MAX_ELEMS) { // the walk stopped: the inputs outside components are still all found, as before
    const has = new Set(out)
    for (const i of scope.querySelectorAll('input')) if (!has.has(i)) out.push(i)
  }
  if (!memo) { memo = new Map(); queueMicrotask(() => { memo = undefined }) }
  memo.set(scope, out.slice())
  return out
}
