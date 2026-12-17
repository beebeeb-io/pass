// Content-script side of the in-page 2FA card (29): when a one-time-code field shows up on the page, ask for the frame's card
// (top right, no click needed). Offered once per field: a dismissed or filled card is not drawn again for the same field.
// Whether this site has a login with a code, whether suggestOtp is on and whether the site is a never-offer site are the
// worker's to say (the frame asks it and closes itself when the answer is no); nothing about the page's field value is read here.

export interface OtpDeps {
  /** The first visible one-time-code field on the page, or undefined (also undefined on a never-offer site). */
  find(): HTMLInputElement | undefined
  /** A card is open. */
  shown(): boolean
  /** Open the 2FA card (frame) for this field, top right. */
  open(input: HTMLInputElement): void
  close(): void
}

/** Pure: should the card open now? One card at a time, and each field is offered once. */
export function shouldOffer(field: object | undefined, shown: boolean, offered: WeakSet<object>): boolean {
  return !!field && !shown && !offered.has(field)
}

/** Watches the page; returns a stop function. */
export function startOtp(d: OtpDeps): () => void {
  const offered = new WeakSet<object>()
  let mine: HTMLInputElement | undefined
  let queued = false
  const check = () => {
    queued = false
    if (mine && !mine.isConnected) { mine = undefined; d.close() }
    const f = d.find()
    if (!shouldOffer(f, d.shown(), offered)) return
    offered.add(f!); mine = f; d.open(f!)
  }
  const soon = () => { if (!queued) { queued = true; queueMicrotask(check) } }
  const mo = new MutationObserver(soon)
  mo.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['style', 'class', 'hidden', 'disabled', 'type'] })
  const timer = window.setInterval(check, 1000) // a field that becomes visible without a DOM change we watch (an animation, a route change)
  soon()
  return () => { mo.disconnect(); clearInterval(timer) }
}
