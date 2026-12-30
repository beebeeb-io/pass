// A windowed list: only the rows near the viewport exist in the DOM, however long the list is. Rows and section headers
// are both rows; each has a fixed height the caller states. The nearest scrolling ancestor is the viewport.

export type WindowedOpts<T> = { rows: T[]; height: (row: T) => number; render: (row: T) => HTMLElement; overscan?: number }
export type WindowedList<T> = { el: HTMLElement; update(rows: T[]): void; scrollTo(index: number): void }

/** Prefix sums: offsets[i] is the top of row i, offsets[n] the total height. */
export function offsetsOf(heights: number[]): number[] {
  const o = new Array<number>(heights.length + 1)
  o[0] = 0
  for (let i = 0; i < heights.length; i++) o[i + 1] = o[i]! + heights[i]!
  return o
}

/** Rows [from, to) that touch the span top..bottom (px from the list top), widened by `overscan` rows each side. */
export function visibleRange(offsets: number[], top: number, bottom: number, overscan: number): [number, number] {
  const n = offsets.length - 1
  if (n <= 0) return [0, 0]
  // first row whose bottom edge is below `top`
  let lo = 0, hi = n
  while (lo < hi) { const mid = (lo + hi) >> 1; if (offsets[mid + 1]! <= top) lo = mid + 1; else hi = mid }
  const first = Math.min(lo, n - 1)
  // first row whose top edge is at or below `bottom`
  lo = first; hi = n
  while (lo < hi) { const mid = (lo + hi) >> 1; if (offsets[mid]! < bottom) lo = mid + 1; else hi = mid }
  return [Math.max(0, first - overscan), Math.min(n, lo + overscan)]
}

/** Heights of the shared list's pieces, read from the design tokens (so they follow the surface and breakpoint): a section header
 *  (.letter: label line + 10 px above, 4 px below, then the list's 4 px gap), a row (.row: 5 px padding twice around the two text
 *  lines, never under --row2) and the 4 px gap that follows the last row of a card. Defaults are the popup's tokens. */
export function listMetrics(): { head: number; row: number; gap: number } {
  const px = (name: string, fb: number) => {
    const v = typeof getComputedStyle === 'function' && typeof document !== 'undefined' && document.documentElement ? parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) : NaN
    return Number.isFinite(v) ? v : fb
  }
  return { head: px('--lh-label', 14) + 14 + 4, row: Math.max(px('--row2', 46), 10 + px('--lh-body', 18) + px('--lh-cap', 14)), gap: 4 }
}

const FIRST_PAINT_PX = 900 // before the list is on the page its viewport is unknown: draw this much

function scrollParent(el: HTMLElement): HTMLElement | undefined {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const oy = getComputedStyle(p).overflowY
    if (oy === 'auto' || oy === 'scroll' || oy === 'overlay') return p
  }
  return (document.scrollingElement as HTMLElement | null) ?? undefined
}

export function windowedList<T>(o: WindowedOpts<T>): WindowedList<T> {
  const overscan = o.overscan ?? 8
  const el = document.createElement('div')
  el.className = 'vl'
  el.style.position = 'relative'
  let rows = o.rows
  let offsets = offsetsOf(rows.map(o.height))
  let live = new Map<number, HTMLElement>()
  let scroller: HTMLElement | undefined
  let onScroll: EventTarget | undefined
  let queued = false
  let tries = 0
  let seen = false

  const viewport = (): [number, number] | undefined => {
    if (!el.isConnected || typeof el.getBoundingClientRect !== 'function') return undefined
    seen = true
    if (!scroller) {
      scroller = scrollParent(el)
      if (scroller) {
        onScroll = scroller === document.scrollingElement ? window : scroller
        onScroll.addEventListener('scroll', schedule, { passive: true })
        window.addEventListener('resize', schedule)
      }
    }
    const isDoc = !scroller || scroller === document.scrollingElement
    const top = (isDoc ? 0 : scroller!.getBoundingClientRect().top) - el.getBoundingClientRect().top
    const h = (isDoc ? window.innerHeight : scroller!.clientHeight) || window.innerHeight
    return [top, top + h]
  }

  function layout() {
    queued = false
    const vp = viewport()
    if (!vp && !el.isConnected) {
      if (tries++ < 30) schedule() // not attached yet: look again next frame
      else seen = true // it is not coming: the next scroll or resize takes the listeners off
    }
    const [from, to] = vp ? visibleRange(offsets, vp[0], vp[1], overscan) : visibleRange(offsets, 0, FIRST_PAINT_PX, 0)
    for (const [i, node] of live) if (i < from || i >= to) { node.remove(); live.delete(i) }
    const add: HTMLElement[] = []
    for (let i = from; i < to; i++) {
      if (live.has(i)) continue
      const slot = document.createElement('div')
      slot.className = 'vl-slot'
      slot.style.position = 'absolute'
      slot.style.left = '0'
      slot.style.right = '0'
      slot.style.top = offsets[i] + 'px'
      slot.style.height = (offsets[i + 1]! - offsets[i]!) + 'px'
      slot.append(o.render(rows[i]!))
      live.set(i, slot)
      add.push(slot)
    }
    if (add.length) el.append(...add)
  }
  function schedule() {
    if (seen && !el.isConnected) { // the list left the page: it listens to nothing until it is back
      onScroll?.removeEventListener('scroll', schedule)
      window.removeEventListener('resize', schedule)
      onScroll = undefined; scroller = undefined
      return
    }
    if (queued) return
    queued = true
    const raf = typeof requestAnimationFrame === 'function' ? requestAnimationFrame : (f: () => void) => setTimeout(f, 16)
    raf(layout)
  }

  function reset() {
    for (const node of live.values()) node.remove()
    live = new Map()
    el.style.height = offsets[offsets.length - 1] + 'px'
    layout()
  }
  reset()

  return {
    el,
    update(next) {
      rows = next
      offsets = offsetsOf(rows.map(o.height))
      tries = 0
      seen = false // it may be on its way back to the page: look again next frame
      reset()
    },
    scrollTo(index) {
      const i = Math.max(0, Math.min(index, rows.length - 1))
      const vp = viewport()
      if (!vp || !scroller) return
      const isDoc = scroller === document.scrollingElement
      const at = (isDoc ? 0 : scroller.getBoundingClientRect().top) - el.getBoundingClientRect().top
      scroller.scrollTop += offsets[i]! - at
      layout()
    },
  }
}
