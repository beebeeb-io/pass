// "Too many tries": the one sentence for a rate limit or a lockout, for the web vault and the extension. No DOM.
// How the end of the wait arrives: `rate_limited:<untilMs>` (the crate's own back-off and the entry's password check),
// `rate_limited:<seconds>`, a server body in the error text (`http 429: {"retry_after":45,...}`), or a bare
// `rate_limited` from a sign-in call, which loses the server's time: `noteRefusal` and `withWait` put it back.

/** The end of the wait as it stands in the error text, in ms since 1970. */
function untilIn(text: string, now: number): number | undefined {
  const code = /rate_limited:(\d+)/.exec(text)
  if (code) { const n = Number(code[1]); return n > 1e12 ? n : now + n * 1000 }
  const until = /rate_limited \(until (\d+)\)/.exec(text)
  if (until) return Number(until[1])
  const after = /retry[_ -]?after\D{0,4}(\d+)/i.exec(text)
  return after ? now + Number(after[1]) * 1000 : undefined
}
const textOf = (e: unknown): string => (e instanceof Error ? e.message : typeof e === 'string' ? e : '')

export const isRateLimited = (e: unknown): boolean => /rate[_ -]?limit|\b429\b|too many (requests|tries)/i.test(textOf(e))

/** When the person may try again, for an error that is a rate limit; undefined when no time is known. */
export const rateLimitedUntil = (e: unknown, now = Date.now()): number | undefined => (isRateLimited(e) ? untilIn(textOf(e), now) : undefined)

const p2 = (n: number) => String(n).padStart(2, '0')
/** The sentence for a known end (ms), or without one. The next whole minute: a time cut to the minute could name one
 *  before the wait has ended. */
export function tooManyUntil(untilMs?: number): string {
  if (!untilMs) return 'Too many tries. Try again in a few minutes.'
  const d = new Date(Math.ceil(untilMs / 60_000) * 60_000)
  return `Too many tries. Try again at ${p2(d.getHours())}:${p2(d.getMinutes())}.`
}
/** The server refused the password itself; no connection, too many tries and a server error are something else. */
export const isWrongPassword = (e: unknown): boolean => /invalid[_ ]credentials|wrong[_ ]password/i.test(textOf(e))
/** The sentence for a thrown error or its text; undefined when it is not a rate limit. */
export const tooMany = (e: unknown, now = Date.now()): string | undefined => (isRateLimited(e) ? tooManyUntil(rateLimitedUntil(e, now)) : undefined)

// The last 429 the page's driver saw, only its time.
let last: { at: number; until: number } | undefined
/** A driver calls this with every answer. */
export function noteRefusal(status: number, body: string): void {
  if (status !== 429) return
  const at = Date.now()
  const until = untilIn(body, at)
  last = until === undefined ? undefined : { at, until }
}
/** Adds the noted time to a bare `rate_limited` code, as `rate_limited (until <ms>)`: the code itself stays as it was. `since`: when the failed call started. */
export function withWait(e: unknown, since: number): unknown {
  if (e instanceof Error && last && last.at >= since && /\brate_limited$/.test(e.message)) e.message += ` (until ${last.until})`
  return e
}
