// Pure formatting helpers (no DOM). English constants: ui/src/i18n catalogs are owned by other tasks.
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
const p2 = (n: number) => String(n).padStart(2, '0')

function toDate(t: number | string | undefined): Date | null {
  if (t === undefined || t === null || t === '') return null
  let ms: number
  if (typeof t === 'number') ms = Math.abs(t) < 1e12 ? t * 1000 : t
  else if (/^\s*-?\d+(\.\d+)?\s*$/.test(t)) { const n = Number(t); ms = Math.abs(n) < 1e12 ? n * 1000 : n }
  else {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(t)
    ms = m ? new Date(+m[1]!, +m[2]! - 1, +m[3]!).getTime() : Date.parse(t)
  }
  if (!Number.isFinite(ms)) return null
  const d = new Date(ms)
  return Number.isNaN(d.getTime()) ? null : d
}

/** "20 Nov 2026, 15:13" (24-hour, local time). Seconds below 1e12 are accepted. Invalid or missing -> ''. */
export function fmtDate(t: number | string | undefined, withTime = true): string {
  const d = toDate(t)
  if (!d) return ''
  const day = `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`
  return withTime ? `${day}, ${p2(d.getHours())}:${p2(d.getMinutes())}` : day
}

/** "12 Apr 1990" */
export const fmtDay = (t: number | string | undefined): string => fmtDate(t, false)

const STATUS_COPY: Record<number, string> = {
  400: 'That did not work. Check what you entered.',
  401: 'You were signed out.',
  403: "You can't do that here.",
  404: 'That is no longer there.',
  409: 'Someone else changed this. Reload and try again.',
  410: 'That has expired.',
  429: 'Too many tries. Wait a moment, then try again.',
}
const SERVER_DOWN = "Beebeeb can't do that right now. Try again in a minute."
const OFFLINE = 'You are offline. Try again when you are back online.'
const GENERIC = 'Something went wrong. Try again.'

/** Turns any thrown value into a sentence safe to show. Never shows "http 403: {json}" or wasm text. */
export function plainError(e: unknown): string {
  const msg = e instanceof Error ? e.message : typeof e === 'string' ? e : ''
  if (/unsafe aliasing|recursive use/.test(msg)) return GENERIC
  const m = /^\s*http\s+(\d{3})\b/i.exec(msg)
  if (m) {
    const s = Number(m[1])
    if (STATUS_COPY[s]) return STATUS_COPY[s]!
    if (s >= 500) return SERVER_DOWN
    return GENERIC
  }
  if (/failed to fetch|networkerror|load failed|network request failed|fetch failed/i.test(msg) ||
      (e instanceof TypeError && /fetch|network/i.test(msg))) return OFFLINE
  if (!msg) return GENERIC
  if (/[{}]/.test(msg) || /\bhttp\s*\d{3}\b/i.test(msg)) return GENERIC
  return msg
}
