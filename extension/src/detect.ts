// Fill rules for cards, identities and one-time codes. Pure (no DOM, no chrome.*), so every rule is testable with plain
// objects; content.ts maps real inputs to FieldInfo and applies the values. Login rules stay in ui/src/detect.ts.
import type { FieldInfo } from '../../ui/src/detect.ts'

export type CardRole = 'cc-number' | 'cc-name' | 'cc-exp' | 'cc-exp-month' | 'cc-exp-year' | 'cc-csc'
export type IdentityRole = 'name' | 'given-name' | 'family-name' | 'email' | 'tel' | 'street' | 'city' | 'postal' | 'region' | 'country' | 'org'
export type FillRole = CardRole | IdentityRole
export type FillKind = 'card' | 'identity' | 'totp'

const CARD: readonly string[] = ['cc-number', 'cc-name', 'cc-exp', 'cc-exp-month', 'cc-exp-year', 'cc-csc']
export const isCardRole = (r: FillRole | null): r is CardRole => !!r && CARD.includes(r)

const AC: Record<string, FillRole> = {
  'cc-number': 'cc-number', 'cc-name': 'cc-name', 'cc-given-name': 'cc-name', 'cc-family-name': 'cc-name', 'cc-exp': 'cc-exp',
  'cc-exp-month': 'cc-exp-month', 'cc-exp-year': 'cc-exp-year', 'cc-csc': 'cc-csc',
  name: 'name', 'given-name': 'given-name', 'family-name': 'family-name', email: 'email', tel: 'tel', 'tel-national': 'tel',
  'street-address': 'street', 'address-line1': 'street', 'address-level2': 'city', 'postal-code': 'postal',
  'address-level1': 'region', country: 'country', 'country-name': 'country', organization: 'org',
}
const hay = (f: FieldInfo) => `${f.name} ${f.id} ${f.placeholder} ${f.label}`.toLowerCase()

/** The card / identity role of one field, or null. `autocomplete` tokens win; names and labels are the fallback. */
export function classifyFill(f: FieldInfo): FillRole | null {
  if (!['text', 'email', 'tel', 'number', ''].includes(f.type)) return null
  for (const tok of f.autocomplete.toLowerCase().split(/\s+/)) if (AC[tok]) return AC[tok]
  const h = hay(f)
  if (/cvc|cvv|csc|card.?(security|verification)|security.?code/.test(h) && /card|cv|csc/.test(h)) return 'cc-csc'
  if (/card.?(number|num|no)\b|cc.?num|ccnumber|credit.?card/.test(h) && !/name|holder/.test(h)) return 'cc-number'
  if (/card.?holder|name.?on.?card|cc.?name|cardname/.test(h)) return 'cc-name'
  if (/mm\s*\/?\s*yy/.test(h)) return 'cc-exp'
  if (/exp.*(month|mm)|(month|mm).*exp/.test(h)) return 'cc-exp-month'
  if (/exp.*(year|yy)|(year|yy).*exp/.test(h)) return 'cc-exp-year'
  if (/\bexp(iry|iration)?\b|valid.?(thru|until)|mm.?\/?.?yy/.test(h)) return 'cc-exp'
  if (/e-?mail/.test(h)) return 'email'
  if (/first.?name|given.?name|fname|voornaam/.test(h)) return 'given-name'
  if (/last.?name|family.?name|surname|lname|achternaam/.test(h)) return 'family-name'
  if (/full.?name|\bname\b/.test(h) && !/user|login|company|org|file|card/.test(h)) return 'name'
  if (/phone|mobile|\btel\b|telefoon/.test(h)) return 'tel'
  if (/street|address|adres/.test(h) && !/e-?mail|ip\b/.test(h)) return 'street'
  if (/\bcity\b|town|woonplaats|stad/.test(h)) return 'city'
  if (/zip|postal|postcode/.test(h)) return 'postal'
  if (/\bstate\b|province|region/.test(h)) return 'region'
  if (/country|land\b/.test(h)) return 'country'
  if (/company|organi[sz]ation|employer|bedrijf/.test(h)) return 'org'
  return null
}

/** What a form is asking for. A card form has a card number; an identity form has at least two distinct identity fields
 * (a lone email box is a login or newsletter field, never an identity form), and never a password. */
export function formCategory(roles: (FillRole | null)[], hasPassword = false): 'card' | 'identity' | 'none' {
  const r = roles.filter((x): x is FillRole => !!x)
  if (r.includes('cc-number') || r.filter(isCardRole).length >= 2) return 'card'
  if (hasPassword) return 'none'
  return new Set(r.filter((x) => !isCardRole(x))).size >= 2 ? 'identity' : 'none'
}

// ---- item → values ----
interface F { name: string; kind?: string; value: string }
interface ItemLike { type?: string; title?: string; fields: F[]; sections?: { fields: F[] }[]; totp?: string; trashed?: number; archived?: number }
const allFields = (it: ItemLike): F[] => [...it.fields, ...(it.sections ?? []).flatMap((s) => s.fields)]
const pick = (fs: F[], re: RegExp, not?: RegExp) => fs.find((f) => f.value && re.test(f.name) && !(not && not.test(f.name)))?.value

/** Trashed and archived items are never offered for fill or matched for update. */
export const live = (it: { trashed?: number; archived?: number }) => !it.trashed && !it.archived

export const digitsOf = (s: string) => s.replace(/\D/g, '')
export function luhn(num: string): boolean {
  const d = digitsOf(num)
  if (d.length < 12 || d.length > 19 || d !== num.replace(/[\s-]/g, '')) return false
  let sum = 0
  for (let i = 0; i < d.length; i++) { let n = +d[d.length - 1 - i]; if (i % 2) { n *= 2; if (n > 9) n -= 9 } sum += n }
  return sum % 10 === 0
}

/** "2027-05", "05/27", "05/2027", "0527", "5 / 27" → { mm: '05', yyyy: '2027' }. */
export function parseExpiry(s: string): { mm: string; yyyy: string } | undefined {
  const t = s.trim()
  let m = /^(\d{4})\s*[-/]\s*(\d{1,2})$/.exec(t)
  let mm: string | undefined, yy: string | undefined
  if (m) { yy = m[1]; mm = m[2] } else if ((m = /^(\d{1,2})\s*[-/ ]\s*(\d{2}|\d{4})$/.exec(t))) { mm = m[1]; yy = m[2] } else if ((m = /^(\d{2})(\d{2})$/.exec(t))) { mm = m[1]; yy = m[2] }
  if (!mm || !yy || +mm < 1 || +mm > 12) return undefined
  return { mm: mm.padStart(2, '0'), yyyy: yy.length === 2 ? `20${yy}` : yy }
}
/** Expiry in the shape a single field wants (by its maxLength): MM/YY by default, MM/YYYY at 7, MMYY at 4. */
export function formatExpiry(e: { mm: string; yyyy: string }, maxLength = -1): string {
  if (maxLength === 4) return e.mm + e.yyyy.slice(2)
  if (maxLength >= 7) return `${e.mm}/${e.yyyy}`
  return `${e.mm}/${e.yyyy.slice(2)}`
}

/** Values of a card item by role. The expiry is split in `cc-exp-month` / `cc-exp-year` too; `cc-exp` is the combined form. */
export function cardValues(it: ItemLike): Partial<Record<CardRole, string>> {
  const fs = allFields(it)
  const out: Partial<Record<CardRole, string>> = {}
  const num = pick(fs, /number|^no\b|card.?no/i)
  if (num) out['cc-number'] = digitsOf(num)
  const name = pick(fs, /holder|name/i)
  if (name) out['cc-name'] = name
  const exp = parseExpiry(pick(fs, /exp|valid/i) ?? '')
  if (exp) { out['cc-exp'] = `${exp.mm}/${exp.yyyy}`; out['cc-exp-month'] = exp.mm; out['cc-exp-year'] = exp.yyyy }
  const csc = pick(fs, /cvc|cvv|csc|security|verification|pin/i)
  if (csc) out['cc-csc'] = csc
  return out
}

export function identityValues(it: ItemLike): Partial<Record<IdentityRole, string>> {
  const fs = allFields(it)
  const out: Partial<Record<IdentityRole, string>> = {}
  const full = pick(fs, /^(full )?name$/i) ?? pick(fs, /name/i, /first|last|given|family|sur|user|company|middle/i)
  const given = pick(fs, /first|given/i) ?? full?.split(/\s+/)[0]
  const family = pick(fs, /last|family|sur/i) ?? (full && full.includes(' ') ? full.split(/\s+/).slice(1).join(' ') : undefined)
  const set = <K extends IdentityRole>(k: K, v?: string) => { if (v) out[k] = v }
  set('name', full ?? [given, family].filter(Boolean).join(' ')); set('given-name', given); set('family-name', family)
  set('email', pick(fs, /e-?mail/i)); set('tel', pick(fs, /phone|mobile|tel/i))
  set('street', pick(fs, /street|address/i, /e-?mail|city|zip|postal|country|state|region|line 2/i))
  set('city', pick(fs, /city|town/i)); set('postal', pick(fs, /zip|postal|postcode/i))
  set('region', pick(fs, /state|province|region/i)); set('country', pick(fs, /country/i)); set('org', pick(fs, /company|organi[sz]ation|employer/i))
  return out
}

/** One-time-code secret of a login, if any: its own, else a field of the kind otp. */
export const hasTotp = (it: ItemLike) => !!(it.totp?.trim() || allFields(it).some((f) => f.kind === 'otp' && f.value.trim()))

// ---- protocol (content script ↔ broker) for the kinds beyond logins; the login messages stay in messages.ts ----
export type KindMsg =
  | { t: 'listKind'; kind: FillKind }
  | { t: 'fillKind'; kind: FillKind; vaultId: string; id: string }
  | { t: 'submittedCard'; number: string; name: string; exp: string; csc: string }
  | { t: 'saveCard' }
  | { t: 'pendingCard' }
export interface KindItem { vaultId: string; id: string; title: string; sub: string }
export interface CardOffer { kind: 'newcard'; title: string }
export interface KindReply {
  ok: boolean
  error?: string
  never?: boolean
  /** The user turned this kind of autofill off in the shared settings. */
  off?: boolean
  /** The background already put the code on the clipboard (and will clear it). */
  copied?: boolean
  state?: 'signed-out' | 'locked' | 'unlocked' | 'not-enabled'
  /** Locked reply of `listKind`: whether a PIN is set and whether a desktop app is paired (the stored record). */
  pin?: boolean
  desktop?: boolean
  items?: KindItem[]
  /** fillKind: role → value (card / identity), or { otp } for a one-time code. */
  values?: Record<string, string>
  offer?: CardOffer
}
export const KIND_MSGS: readonly string[] = ['listKind', 'fillKind', 'submittedCard', 'saveCard', 'pendingCard']

/** Autofill settings (PM-15c analogue). Read from the shared settings; everything is on until the user turns it off. */
export interface Autofill { logins: boolean; cards: boolean; identities: boolean; totp: boolean; savePrompt: boolean
  /** The click-to-fill card on a login field (Settings > Autofill "fillOnClick"). */
  fillOnClick: boolean
  /** The "update login" save prompt ("offerUpdate"). One-time code suggestions ride on `totp`. */
  offerUpdate: boolean }
/** cards and identities are never filled inline (crypto-review X4); they stay copy-only in the popup / vault view. */
export const AUTOFILL_DEFAULT: Autofill = { logins: true, cards: false, identities: false, totp: true, savePrompt: true, fillOnClick: true, offerUpdate: true }
export function normAutofill(raw: unknown): Autofill {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const o = { ...AUTOFILL_DEFAULT }
  for (const k of Object.keys(o) as (keyof Autofill)[]) if (typeof r[k] === 'boolean') o[k] = r[k] as boolean
  o.cards = false; o.identities = false
  return o
}

// ---- inline menu gates (crypto-review X4/X5) ----
/** Kinds the inline menu may list or fill. Cards and identities are refused by the broker whatever the settings say. */
export const INLINE_KINDS: readonly FillKind[] = ['totp']
/** The menu opens only on a real pointer press or key release on the field, never on focusin (a page can script focus()). */
export const opensMenu = (type: string, isTrusted: boolean) => isTrusted && (type === 'pointerdown' || type === 'keyup')
/** A field is fillable only if it has a real size and neither it nor an ancestor is hidden or (nearly) transparent. */
export function fillableBox(w: number, h: number, chain: { visibility: string; opacity: string; display: string }[]): boolean {
  if (!(w > 4 && h > 4)) return false
  return chain.every((c) => c.visibility !== 'hidden' && c.display !== 'none' && !(parseFloat(c.opacity) < 0.1))
}
/** A click on the menu counts only if the menu has been open 500 ms, is fully opaque with all ancestors, and is what the pointer hit. */
export const MENU_MIN_AGE_MS = 500
export const clickSafe = (ageMs: number, opacities: string[], hitIsHost: boolean, effects: { filter: string; clipPath: string }[] = []) =>
  ageMs >= MENU_MIN_AGE_MS && hitIsHost && opacities.every((o) => parseFloat(o) === 1) &&
  effects.every((e) => !/opacity\(/.test(e.filter) && (e.clipPath === '' || e.clipPath === 'none'))

/** The password to capture from a form's filled password fields (document order). A change form has current + new
 *  (+ confirm): take the field marked new-password, else the one after the first (current) one. Sign-up and login
 *  forms with one field give that field. */
export function pickNewPassword<T extends { autocomplete?: string }>(fields: T[]): T | undefined {
  const marked = fields.find((f) => (f.autocomplete ?? '').toLowerCase().split(/\s+/).includes('new-password'))
  if (marked) return marked
  const cur = fields.findIndex((f) => (f.autocomplete ?? '').toLowerCase().split(/\s+/).includes('current-password'))
  if (cur >= 0 && fields.length > 1) return fields[cur === 0 ? 1 : 0]
  return fields.length > 1 ? fields[1] : fields[0]
}
