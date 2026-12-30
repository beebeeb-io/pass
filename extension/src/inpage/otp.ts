// Content-script side of the in-page 2FA card (29): when a one-time-code field shows up on the page, ask for the frame's card
// (top right, no click needed). Offered once per field: a dismissed or filled card is not drawn again for the same field.
// Whether this site has a login with a code, whether suggestOtp is on and whether the site is a never-offer site are the
// worker's to say (the frame asks it and closes itself when the answer is no); nothing about the page's field value is read here.

export interface OtpDeps {
  /** The page has at least one input to look at. */
  any(): boolean
  /** The first visible one-time-code field on the page, or undefined (also undefined on a never-offer site). */
  find(): HTMLInputElement | undefined
  /** A card is open. */
  shown(): boolean
  /** Open the 2FA card (frame) for this field, top right. */
  open(input: HTMLInputElement): void
  close(): void
}

/** At most one check per half second. */
export const CHECK_MS = 500
/** Pure: milliseconds until the next check is allowed; 0 = now. `last` is 0 when no check ran yet. */
export function nextCheck(now: number, last: number): number {
  if (last === 0) return 0
  const wait = last + CHECK_MS - now
  return wait > 0 ? wait : 0
}

/** Pure: should the card open now? One card at a time, and each field is offered once. */
export function shouldOffer(field: object | undefined, shown: boolean, offered: WeakSet<object>): boolean {
  return !!field && !shown && !offered.has(field)
}

/** Watches the page; returns a stop function. */
export function startOtp(d: OtpDeps): () => void {
  const offered = new WeakSet<object>()
  let mine: HTMLInputElement | undefined
  let last = 0
  let micro = false
  let pending: number | undefined
  let stopped = false
  const check = () => {
    if (mine && !mine.isConnected) { mine = undefined; d.close() }
    if (document.hidden || !d.any()) return
    const f = d.find()
    if (!shouldOffer(f, d.shown(), offered)) return
    offered.add(f!); mine = f; d.open(f!)
  }
  const run = () => { last = Date.now(); check() }
  const soon = () => {
    if (stopped) return
    const wait = nextCheck(Date.now(), last)
    if (wait === 0) {
      if (!micro) { micro = true; queueMicrotask(() => { micro = false; if (!stopped) run() }) }
      return
    }
    if (pending === undefined) pending = window.setTimeout(() => { pending = undefined; if (!stopped) run() }, wait)
  }
  const mo = new MutationObserver(soon)
  mo.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['style', 'class', 'hidden', 'disabled', 'type'] })
  const timer = window.setInterval(run, 1500) // a field that becomes visible without a DOM change we watch (an animation, a route change)
  const onVisibility = () => { if (!document.hidden) soon() }
  document.addEventListener('visibilitychange', onVisibility)
  soon()
  return () => {
    stopped = true
    mo.disconnect()
    clearInterval(timer)
    if (pending !== undefined) clearTimeout(pending)
    document.removeEventListener('visibilitychange', onVisibility)
  }
}
