// The server's time, from the Date header of the last answer a driver saw. A page may read that header only when the API exposes
// it to its origin; without it there is no server time.
let last: { ms: number; at: number } | undefined
/** A driver calls this with every answer. */
export function noteServerTime(r: Response): void {
  const ms = Date.parse(r.headers?.get('date') ?? '')
  if (Number.isFinite(ms)) last = { ms, at: performance.now() }
}
/** Never ahead of the server: the time since that answer does not count a sleep of the computer everywhere. */
export const serverNow = (): number | undefined => last && Math.round(last.ms + performance.now() - last.at)
