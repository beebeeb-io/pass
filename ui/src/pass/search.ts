// One search ranking for the web vault, the popup and the in-page card (Guus 12-17).
// Tier 0: title, host (full, with port: localhost:3001) or username/email. Tier 1: URL path and query, below every host match.
// Tier 2: notes and every other field. No match: -1. Pure: no DOM, no chrome.*.
import type { Item } from '../pass.ts'

/** Lower-cased host with port of a saved URL ("https://a.b:3001/x?y" → "a.b:3001"); '' when it does not parse. */
export function fullHost(u: string): string {
  const s = u.trim()
  if (!s) return ''
  try { return new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : 'https://' + s).host.toLowerCase().replace(/\.(?=$|:)/, '') } catch { return '' }
}

/** Path, query and fragment of a saved URL, lower-cased ('' when none). */
function rest(u: string): string {
  const s = u.trim()
  try { const x = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : 'https://' + s); return (x.pathname.replace(/^\/$/, '') + x.search + x.hash).toLowerCase() } catch { return s.toLowerCase() }
}

/** Username or email of a login/identity-like item: first visible field named user or email. */
export const usernameOf = (item: Item): string =>
  item.fields.find((f) => /user|email/i.test(f.name) && f.kind !== 'hidden' && f.kind !== 'otp' && f.value)?.value ?? ''

interface Hay { t0: string[]; t1: string[]; t2: string[] }
const cache = new WeakMap<Item, Hay>()
const hayOf = (item: Item): Hay => {
  let h = cache.get(item)
  if (!h) {
    const user = item.fields.filter((f) => f.kind !== 'hidden' && f.kind !== 'otp' && /user|email/i.test(f.name)).map((f) => f.value)
    h = {
      t0: [item.title, ...item.urls.map(fullHost), ...user].map((s) => s.toLowerCase()),
      t1: item.urls.map(rest).filter(Boolean),
      t2: [item.notes ?? '', ...item.fields.flatMap((f) => (f.kind === 'hidden' || f.kind === 'otp' ? [f.name] : [f.name, f.value]))].map((s) => s.toLowerCase()),
    }
    cache.set(item, h)
  }
  return h
}

/** 0 = title/host/username match, 1 = URL path or query only, 2 = notes or other fields, -1 = no match. `q` is trimmed and lower-cased here. */
export function matchTier(item: Item, q: string): number {
  const n = q.trim().toLowerCase()
  if (!n) return 0
  const h = hayOf(item)
  if (h.t0.some((s) => s.includes(n))) return 0
  if (h.t1.some((s) => s.includes(n))) return 1
  if (h.t2.some((s) => s.includes(n))) return 2
  return -1
}

/** Matches only, best tier first, `order` (default: keep the input order) inside a tier. */
export function rankBy<T>(rows: T[], itemOf: (r: T) => Item, q: string, order?: (a: T, b: T) => number): T[] {
  const out: { r: T; t: number; i: number }[] = []
  rows.forEach((r, i) => { const t = matchTier(itemOf(r), q); if (t >= 0) out.push({ r, t, i }) })
  return out.sort((a, b) => a.t - b.t || (order ? order(a.r, b.r) : 0) || a.i - b.i).map((x) => x.r)
}
