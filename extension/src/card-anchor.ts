// Whether the field an in-page card hangs under is still a place for the card: still in the page, shown, and at least partly in the viewport.
export type AnchorState = 'ok' | 'gone'
export function anchorState(connected: boolean, visibleBox: boolean, r: { left: number; top: number; right: number; bottom: number }, vw: number, vh: number): AnchorState {
  if (!connected || !visibleBox) return 'gone'
  return r.bottom <= 0 || r.top >= vh || r.right <= 0 || r.left >= vw ? 'gone' : 'ok'
}
