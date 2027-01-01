// Pure list helpers for the screens (no DOM, no chrome.*).
import { fillableUrl, hostOf } from './detect.ts'
import { fullHost, matchTier, rankBy, usernameOf } from './pass/search.ts'
import { isPublicSuffix, savedHost, tier } from './site.ts'
import type { Tier } from './site.ts'
import type { Item, ItemRow, ItemType, UsedMap } from './pass.ts'

/** One collator for every title sort: `localeCompare` with options builds a new one per call, which is slow on 1000+ rows. */
const collator = new Intl.Collator(undefined, { sensitivity: 'base' })
const titleOrder = (a: string, b: string) => collator.compare(a, b)

export function filterItems(rows: ItemRow[], type: ItemType | 'all', q: string): ItemRow[] {
  // Title, host (with port) and username first, URL path/query next, notes and other fields last; titles A-Z inside a tier.
  return rankBy(rows.filter((r) => type === 'all' || r.item.type === type), (r) => r.item, q, (a, b) => titleOrder(a.item.title, b.item.title))
}

export function groupByLetter(rows: ItemRow[]): [string, ItemRow[]][] {
  const m = new Map<string, ItemRow[]>()
  for (const r of rows) {
    const c = r.item.title.trim()[0]?.toUpperCase() ?? '#'
    const k = /[A-Z]/.test(c) ? c : '#'
    const g = m.get(k)
    if (g) g.push(r); else m.set(k, [r])
  }
  return [...m.entries()]
}

/** Field lookup by the exact names the importers and the web app write (Cardholder, Brand, Number, Expiry, Name, Email, ...). */
const named = (item: Item, ...names: string[]) => {
  for (const n of names) {
    const v = item.fields.find((f) => f.name.trim().toLowerCase() === n.toLowerCase() && f.value.trim())?.value.trim()
    if (v) return v
  }
  return undefined
}
export function subtitle(item: Item): string {
  if (item.type === 'card') {
    const digits = (named(item, 'Number') ?? '').replace(/\D/g, '')
    const parts = [named(item, 'Brand'), digits ? `•••• ${digits.slice(-4)}` : '', named(item, 'Expiry') ? `exp ${named(item, 'Expiry')}` : ''].filter(Boolean)
    if (parts.length) return parts.join(' · ')
    return named(item, 'Cardholder') ?? 'Card'
  }
  if (item.type === 'identity') {
    const parts = [named(item, 'Name'), named(item, 'Email'), named(item, 'Company')].filter(Boolean).slice(0, 2)
    return parts.length ? parts.join(' · ') : (named(item, 'Address', 'Phone') ?? 'Identity')
  }
  // Username or email; the host (not the full URL) only when there is none.
  return usernameOf(item) || item.urls.map(fullHost).find(Boolean) || TYPE_LABEL[item.type] || item.type
}

/** A saved website as an address: no scheme means https, a wildcard counts as the host behind it. */
function savedUrl(saved: string): URL | undefined {
  const s = saved.trim().replace(/^([a-z][a-z0-9+.-]*:\/\/)?\*\./i, '$1')
  try { return new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : 'https://' + s) } catch { return undefined }
}
/** How an item fits a page: the best of its websites. `path`: length of that website's path. `site`: its host, when it is another address of the site. */
export interface SiteFit { tier: Tier; path: number; site?: string }
const TIER_ORDER: Record<Tier, number> = { page: 0, host: 1, site: 2 }
/** This page first, then this host, then the rest of the site; inside one of those the longest path. No fit goes last. */
export const byFit = (a: SiteFit | undefined, b: SiteFit | undefined): number =>
  (a ? TIER_ORDER[a.tier] : 3) - (b ? TIER_ORDER[b.tier] : 3) || (b?.path ?? 0) - (a?.path ?? 0)
/** Whether, and how, an item belongs to the page. The one rule for the card, the fill, the popup and "Fill into this tab". */
export function siteFit(item: Pick<Item, 'urls'>, pageUrl: string): SiteFit | undefined {
  let best: SiteFit | undefined
  for (const u of item.urls) {
    const t = tier(u, pageUrl)
    if (!t) continue
    const host = savedHost(u), saved = savedUrl(u)
    // Under a public suffix "www." is a customer like any other: only the very same host is the same owner.
    if (isPublicSuffix(host) && hostOf(saved?.href ?? '') !== hostOf(pageUrl)) continue
    const fit: SiteFit = { tier: t, path: saved?.pathname.replace(/\/+$/, '').length ?? 0, ...(t === 'site' ? { site: host } : {}) }
    if (!best || byFit(fit, best) < 0) best = fit
  }
  return best
}
/**
 * A one-time code is offered on the saved host and on what is under it, never on a sibling or the parent: stricter
 * than a login. On a public suffix (wordpress.com) only on that very host, as each name under it has its own owner.
 */
export function urlMatchesOtp(itemUrl: string, pageUrl: string): boolean {
  const saved = hostOf(savedUrl(itemUrl)?.href ?? ''), a = savedHost(itemUrl), b = hostOf(pageUrl)
  if (!a || !b || !fillableUrl(pageUrl) || (!a.includes('.') && a !== 'localhost')) return false
  // On a public suffix (www.github.io) only that very host: "www." on it is its own owner, as in siteFit.
  if (isPublicSuffix(a)) return b === a
  return b === saved || b === a || b.endsWith('.' + a)
}
/** Logins that belong to the page's site (same rule and order as the inline menu). */
export function siteRows(rows: ItemRow[], pageUrl: string): ItemRow[] {
  return rows.flatMap((r) => { const fit = r.item.type === 'login' ? siteFit(r.item, pageUrl) : undefined; return fit ? [{ r, fit }] : [] })
    .sort((a, b) => byFit(a.fit, b.fit) || titleOrder(a.r.item.title, b.r.item.title)).map((x) => x.r)
}
/** Newest use of an item over all its keys (ms), 0 when never. */
export const newestUse = (keys: Record<string, number> | undefined): number => Math.max(0, ...Object.values(keys ?? {}))
/** Most recent of used, created or changed (ms), 0 when none is set. */
export const recentAt = (r: ItemRow, used: UsedMap): number => Math.max(newestUse(used[r.id]), r.item.created || 0, r.item.updated || 0)
/** Newest first by the last of used, created or changed (synced uses: item id → key → ms); rows with no time are dropped. */
export function recentRows(rows: ItemRow[], used: UsedMap, max = 3): ItemRow[] {
  return rows.map((r) => ({ r, at: recentAt(r, used) })).filter((x) => x.at > 0).sort((a, b) => b.at - a.at).slice(0, max).map((x) => x.r)
}
/** The key a use is stored under (as iOS SiteMatch builds it: lowercase host, no www.): the page host for a fill, else the
 *  item's first URL host, else `app`. */
export function usageKey(item: Pick<Item, 'urls'>, pageUrl?: string): string {
  const host = (u: string) => hostOf(u).replace(/^www\./, '')
  return (pageUrl && host(pageUrl)) || host(item.urls?.[0] ?? '') || 'app'
}

export const TYPE_LABEL: Record<ItemType, string> = { login: 'Login', note: 'Note', card: 'Card', identity: 'Identity',
  password: 'Password', custom: 'Custom', wifi: 'Wi-Fi', ssh: 'SSH key', passport: 'Passport',
  driver_licence: 'Driver licence', api_credential: 'API credential', document: 'Document', passkey: 'Passkey', account: 'Account' }
const TYPE_WORD: Partial<Record<ItemType, string>> = { custom: 'custom item', wifi: 'Wi-Fi network', ssh: 'server', api_credential: 'API credential' }
/** The kind of an item inside a sentence: "New server", "Edit Wi-Fi network". */
export const typeWord = (type: ItemType): string => TYPE_WORD[type] ?? (TYPE_LABEL[type] ?? type).toLowerCase()
/** Plural type names for the list column chips (All, Logins, Notes, Servers, Cards). */
export const TYPE_PLURAL: Partial<Record<ItemType, string>> = { login: 'Logins', note: 'Notes', ssh: 'Servers', card: 'Cards' }
export const CHIP_TYPES: ItemType[] = ['login', 'note', 'ssh', 'card']
export const GROUP_LABEL: Record<ItemType, string> = { login: 'Logins', note: 'Notes', card: 'Cards', identity: 'Identities',
  password: 'Passwords', custom: 'Custom items', wifi: 'Wi-Fi networks', ssh: 'SSH keys', passport: 'Passports',
  driver_licence: 'Driver licences', api_credential: 'API credentials', document: 'Documents', passkey: 'Passkeys', account: 'Account' }

/** Chip filters shown in the popup: only the kinds the vault actually holds, after "All". */
export function chipKinds(rows: ItemRow[]): (ItemType | 'all')[] {
  const present = (['login', 'card', 'identity', 'note'] as const).filter((t) => rows.some((r) => r.item.type === t))
  return ['all', ...present]
}

/** "All" lists the kinds in sections (Logins by letter is the legacy view; cards and identities get their own). */
export function groupByKind(rows: ItemRow[]): [ItemType, ItemRow[]][] {
  return (['login', 'card', 'identity', 'note'] as const)
    .map((t) => [t, rows.filter((r) => r.item.type === t)] as [ItemType, ItemRow[]])
    .filter(([, rs]) => rs.length)
}

export const groupCode = (c: string) => (c.length === 6 ? `${c.slice(0, 3)} ${c.slice(3)}` : c.length === 8 ? `${c.slice(0, 4)} ${c.slice(4)}` : c)

// ---- Web list (task 65): ListFilter, pinned on top, expiry. All pure, on device. ----
import type { ListFilter } from './pass/types.ts'

const DAY = 86_400_000
export const TRASH_DAYS = 30
export const EXPIRY_DAYS = 60
const norm = (s: string) => s.trim().toLowerCase()

/** Username-like values: visible fields whose name says user or email. */
const usernames = (item: Item): string[] =>
  item.fields.filter((f) => f.kind !== 'hidden' && f.kind !== 'otp' && /user|email/i.test(f.name) && f.value).map((f) => f.value)

/** Query over title, username, urls, notes, field names, visible field values and tags (never hidden values): the same set the ranking (pass/search.ts) scores. */
const queryHay = new WeakMap<Item, string[]>()
export function matchesQuery(item: Item, q: string): boolean {
  const n = norm(q)
  if (!n) return true
  let h = queryHay.get(item)
  if (!h) {
    h = [item.title, ...usernames(item), ...item.urls, ...item.fields.map((f) => f.name), ...item.fields.filter((f) => f.kind !== 'hidden' && f.kind !== 'otp').map((f) => f.value), item.notes ?? '', ...(item.tags ?? [])].map((s) => s.toLowerCase())
    queryHay.set(item, h)
  }
  return h.some((s) => s.includes(n))
}

/** Which "view" a row is in: trash wins over archive; both stay out of the normal lists. */
export const viewOf = (item: Item): 'trash' | 'archived' | 'active' => (item.trashed ? 'trash' : item.archived ? 'archived' : 'active')

/** `vaultOf` lets the caller filter rows from several vaults; rows of one vault need no `vaultId` match. */
export function matchesFilter(r: ItemRow, f: ListFilter, vaultOf?: (r: ItemRow) => string | undefined): boolean {
  const it = r.item
  const v = viewOf(it)
  if (f.trash ? v !== 'trash' : f.archived ? v !== 'archived' : v !== 'active') return false
  if (f.type && it.type !== f.type) return false
  if (f.vaultId && vaultOf && vaultOf(r) !== f.vaultId) return false
  if (f.tag && !(it.tags ?? []).some((x) => norm(x) === norm(f.tag!))) return false
  if (f.favorites && !it.favorite) return false
  return matchesQuery(it, f.q ?? '')
}

const byTitle = (a: ItemRow, b: ItemRow) => titleOrder(a.item.title, b.item.title)
/** Pinned first (inside the trash and archive views too), then by title. */
export const sortRows = (rows: ItemRow[]): ItemRow[] =>
  [...rows].sort((a, b) => Number(!!b.item.pinned) - Number(!!a.item.pinned) || byTitle(a, b))

export const applyFilter = (rows: ItemRow[], f: ListFilter, vaultOf?: (r: ItemRow) => string | undefined): ItemRow[] => {
  const s = sortRows(rows.filter((r) => matchesFilter(r, f, vaultOf)))
  if (!f.q?.trim()) return s
  // Ranked (title/host/username, then URL path, then the rest), same order as popup and in-page.
  const tier = (r: ItemRow) => Math.max(0, matchTier(r.item, f.q!))
  return s.map((r) => ({ r, t: tier(r) })).sort((a, b) => a.t - b.t).map((x) => x.r)
}

/** Pinned rows on their own, the rest by letter (a pinned row is not repeated under its letter). */
export function listSections(rows: ItemRow[]): { pinned: ItemRow[]; letters: [string, ItemRow[]][] } {
  const pinned = rows.filter((r) => r.item.pinned)
  return { pinned, letters: groupByLetter(rows.filter((r) => !r.item.pinned)) }
}
export const railLetters = (letters: [string, ItemRow[]][]): string[] => letters.map(([l]) => l)

/** End of the expiry day, ms UTC. "YYYY-MM" is valid through the last day of that month. */
export function expiryEnd(expires: string): number | undefined {
  const m = /^(\d{4})-(\d{2})(?:-(\d{2}))?$/.exec(expires.trim())
  if (!m) return undefined
  const y = +m[1]!, mo = +m[2]!
  if (mo < 1 || mo > 12) return undefined
  if (m[3]) { const d = +m[3]; return d >= 1 && d <= 31 ? Date.UTC(y, mo - 1, d + 1) : undefined }
  return Date.UTC(y, mo, 1)
}
export const EXPIRING_TYPES: ItemType[] = ['card', 'identity', 'passport', 'driver_licence']
/** Badge rule: a card or ID that has expired, or expires within 60 days. */
export function expiryState(item: Item, now = Date.now()): 'expired' | 'soon' | undefined {
  if (!item.expires || !EXPIRING_TYPES.includes(item.type)) return undefined
  const end = expiryEnd(item.expires)
  if (end === undefined) return undefined
  if (end <= now) return 'expired'
  return end - now <= EXPIRY_DAYS * DAY ? 'soon' : undefined
}

export const daysLeft = (item: Item, now = Date.now()): number =>
  Math.max(0, Math.ceil(((item.trashed ?? now) + TRASH_DAYS * DAY - now) / DAY))

/** Counts of the type chips over the rows that are in the current view (before the type filter). */
export function typeCounts(rows: ItemRow[], f: ListFilter): [ItemType, number][] {
  const m = new Map<ItemType, number>()
  for (const r of rows) if (matchesFilter(r, { ...f, type: undefined })) m.set(r.item.type, (m.get(r.item.type) ?? 0) + 1)
  return [...m.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
}
