// Pure formatting helpers (no DOM). English constants: ui/src/i18n catalogs are owned by other tasks.
import { t } from '../i18n.ts'
import { isWrongPassword, tooMany } from '../rate-limit.ts'
import { planRefusalIn, PLAN_LINE } from '../pass.ts'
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

/** A typed day ("12 Apr 1990", "12 April 1990" or "1990-04-12") as "1990-04-12"; undefined when it is no day. */
export function parseDay(v: string): string | undefined {
  const s = v.trim(), iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s), txt = /^(\d{1,2})\s+([A-Za-z]{3})[a-z]*\.?\s+(\d{4})$/.exec(s)
  if (!iso && !txt) return undefined
  const y = +(iso ? iso[1]! : txt![3]!), d = +(iso ? iso[3]! : txt![1]!)
  const mo = iso ? +iso[2]! : MONTHS.findIndex((m) => m.toLowerCase() === txt![2]!.toLowerCase()) + 1
  const dt = new Date(Date.UTC(y, mo - 1, d))
  return y && mo && dt.getUTCFullYear() === y && dt.getUTCMonth() === mo - 1 && dt.getUTCDate() === d ? `${y}-${p2(mo)}-${p2(d)}` : undefined
}

const STATUS_COPY: Record<number, string> = {
  400: 'That did not work. Check what you entered.',
  401: 'You were signed out.',
  403: "You can't do that here.",
  404: 'That is no longer there.',
  409: 'Someone else changed this. Reload and try again.',
  410: 'That has expired.',
}
const SERVER_DOWN = "Beebeeb can't do that right now. Try again in a minute."
const OFFLINE = 'You are offline. Try again when you are back online.'
const GENERIC = 'Something went wrong. Try again.'
const UNFINISHED = "Pass couldn't finish this. Check your connection, then try again."
/** Codes of the crate with a sentence of their own (they arrive as `auth: <code>`). Not `travel_mode_on`, the server's own word. */
const CODE_COPY: [RegExp, string][] = [
  [/\bkey_entry_not_yours\b/, 'Only the owner of this vault can change this entry.'],
  [/\bkey_entry_open\b/, UNFINISHED],
  [/^(auth:\s*)?travel_mode\b/, 'Travel mode is on in your account. Turn it off, then try again.'],
  [/\bkey_entry_check\b/, GENERIC],
  [/\bpartial_token_expired\b/, 'That took too long. Go back and enter your password again.'],
]
/** The crate's own errors by how their text starts. Asked after the browser's words for no connection, which arrive inside `network: ...`. */
const CRATE_COPY: [RegExp, string][] = [
  [/^bad format: this item needs a newer version of the app/, 'This item needs a newer version of Pass. Nothing was changed.'],
  [/^network:/, UNFINISHED],
  [/^conflict\b/, STATUS_COPY[409]!], // `conflict:<revision>`, and `conflict on item ...`
  [/^limit exceeded: vault has \d+ items/, 'This vault is full. Use another vault.'],
  [/^limit exceeded: item is \d+ bytes/, 'This item is too big to save. A long note is often the reason.'],
  [/^(bad format|encryption failed|decryption failed|unknown vault|cache|limit exceeded)\b/, GENERIC],
]

/** Turns any thrown value into a sentence safe to show. Never shows "http 403: {json}", "auth: server", "network: bad response" or wasm text. */
export function plainError(e: unknown): string {
  const msg = e instanceof Error ? e.message : typeof e === 'string' ? e : ''
  const limited = tooMany(msg)
  if (limited) return limited
  const said = planRefusalIn(msg)
  if (said) return PLAN_LINE[said]
  if (msg === 'locked') return 'Pass is locked.'
  if (msg === 'offline_read_only') return OFFLINE
  const known = CODE_COPY.find(([code]) => code.test(msg))
  if (known) return known[1]
  if (/^auth:/.test(msg)) { // core's sign-in and password-check codes
    if (isWrongPassword(msg)) return 'That password is not right.'
    return /^auth:\s*(server|protocol|opaque_unavailable)\b/.test(msg) ? SERVER_DOWN : GENERIC
  }
  if (/unsafe aliasing|recursive use/.test(msg)) return GENERIC
  if (/item_has_attachments/.test(msg)) return t('item.move.hasFiles')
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
  const own = CRATE_COPY.find(([start]) => start.test(msg))
  if (own) return own[1]
  if (/[{}]/.test(msg) || /\bhttp\s*\d{3}\b/i.test(msg)) return GENERIC
  return msg
}
