// Pure list helpers for the screens (no DOM, no chrome.*).
import { urlMatches } from './detect.ts'
import type { Item, ItemRow, ItemType } from './pass.ts'

export function filterItems(rows: ItemRow[], type: ItemType | 'all', q: string): ItemRow[] {
  const n = q.trim().toLowerCase()
  return rows
    .filter((r) => type === 'all' || r.item.type === type)
    .filter((r) =>
      !n ||
      [r.item.title, ...r.item.urls, ...r.item.fields.map((f) => f.name),
        ...r.item.fields.filter((f) => f.kind !== 'hidden' && f.name.toLowerCase().includes('user')).map((f) => f.value),
      ].some((s) => s.toLowerCase().includes(n)),
    )
    .sort((a, b) => a.item.title.localeCompare(b.item.title, undefined, { sensitivity: 'base' }))
}

export function groupByLetter(rows: ItemRow[]): [string, ItemRow[]][] {
  const m = new Map<string, ItemRow[]>()
  for (const r of rows) {
    const c = r.item.title.trim()[0]?.toUpperCase() ?? '#'
    const k = /[A-Z]/.test(c) ? c : '#'
    m.set(k, [...(m.get(k) ?? []), r])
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
  const u = item.fields.find((f) => /user|email/i.test(f.name) && f.kind !== 'hidden' && f.value)
  return u?.value || item.urls[0] || item.type
}

/** Logins whose saved website matches the page (same rule the inline menu uses). */
export function siteRows(rows: ItemRow[], pageUrl: string): ItemRow[] {
  return rows.filter((r) => r.item.type === 'login' && r.item.urls.some((u) => urlMatches(u, pageUrl)))
}
/** Most recently opened first; ids that no longer exist are dropped. */
export function recentRows(rows: ItemRow[], ids: string[], max = 3): ItemRow[] {
  const byId = new Map(rows.map((r) => [r.id, r]))
  return ids.map((i) => byId.get(i)).filter((r): r is ItemRow => !!r).slice(0, max)
}
export const pushRecent = (ids: string[], id: string, max = 8) => [id, ...ids.filter((i) => i !== id)].slice(0, max)

export const TYPE_LABEL: Record<ItemType, string> = { login: 'Login', note: 'Note', card: 'Card', identity: 'Identity',
  password: 'Password', custom: 'Custom', wifi: 'Wi-Fi', ssh: 'SSH key', passport: 'Passport',
  driver_licence: 'Driver licence', api_credential: 'API credential', document: 'Document', passkey: 'Passkey' }
export const GROUP_LABEL: Record<ItemType, string> = { login: 'Logins', note: 'Notes', card: 'Cards', identity: 'Identities',
  password: 'Passwords', custom: 'Custom items', wifi: 'Wi-Fi networks', ssh: 'SSH keys', passport: 'Passports',
  driver_licence: 'Driver licences', api_credential: 'API credentials', document: 'Documents', passkey: 'Passkeys' }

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
