// Pure rules for editing items: templates, validation, URL rule, custom fields, flags. No DOM, no wasm.
import type { Field, FieldKind, Item, ItemType, Section } from './pass.ts'
import { t } from './i18n.ts'

export const CONFLICT_MSG = 'This item was changed on another device. Your edit was not saved. Reload to see the latest version.'
/** wasm rejects a stale save with `conflict:<revision>`. */
export const isConflict = (e: unknown) => /conflict:/i.test(String((e as Error)?.message ?? e))
export function mapConflict(e: unknown): Error {
  return isConflict(e) ? new Error(CONFLICT_MSG) : (e instanceof Error ? e : new Error(String(e)))
}

type Spec = [name: string, kind: FieldKind]
/** Mirrors core `template(type)`; the names are what the item view and the fill logic look for. */
export const TEMPLATES: Record<ItemType, Spec[]> = {
  login: [['Username', 'text'], ['Password', 'hidden']],
  note: [],
  card: [['Cardholder', 'text'], ['Number', 'hidden'], ['Expiry', 'month'], ['CVC', 'hidden'], ['PIN', 'pin']],
  identity: [['Full name', 'text'], ['Email', 'email'], ['Phone', 'phone'], ['Birth date', 'date'], ['Address', 'multiline'], ['Company', 'text']],
  password: [['Password', 'hidden']],
  custom: [],
  wifi: [['Network name (SSID)', 'text'], ['Password', 'hidden'], ['Security', 'text']],
  ssh: [['Host', 'text'], ['User', 'text'], ['Password', 'hidden'], ['Private key', 'ssh_private'], ['Public key', 'ssh_public'], ['Fingerprint', 'text']],
  passport: [['Full name', 'text'], ['Number', 'text'], ['Country', 'text'], ['Issued', 'date'], ['Expires', 'date']],
  driver_licence: [['Full name', 'text'], ['Number', 'text'], ['Country', 'text'], ['Issued', 'date'], ['Expires', 'date']],
  api_credential: [['Key ID', 'text'], ['Secret', 'hidden'], ['Endpoint', 'url']],
  document: [],
  passkey: [],
  account: [], // made by Beebeeb, never as a new item
}
/** The types in the new-item menu (PM-07g), in order. */
export const NEW_TYPES: ItemType[] = ['login', 'password', 'note', 'card', 'identity', 'ssh', 'wifi', 'api_credential', 'passport', 'driver_licence', 'document', 'custom']
/** The kinds a user can add as a custom field (PM-07h). */
export const CUSTOM_KINDS: FieldKind[] = ['text', 'hidden', 'url', 'email', 'phone', 'date', 'otp']

let seq = 0
export const newFieldId = () => (globalThis.crypto?.randomUUID?.() ?? `f${Date.now()}${seq++}`)

export function blankItem(type: ItemType, now = Date.now()): Item {
  return { v: 2, type, title: '', urls: [], notes: '', created: now, updated: now, sections: [], tags: [], favorite: false, pinned: false,
    fields: TEMPLATES[type].map(([name, kind]) => ({ id: newFieldId(), name, kind, value: '' })) }
}

// ---- URL rule ----

const SCHEME = /^[a-z][a-z0-9+.-]*:(?!\d+(?:[/?#]|$))/i
/** Trim, add https:// when there is no scheme, refuse every scheme but http and https. '' stays ''. */
export function normalizeUrl(raw: string): string {
  const u = raw.trim()
  if (!u) return ''
  if (SCHEME.test(u)) {
    if (!/^https?:\/\//i.test(u)) throw new Error(t('editor.err.scheme', { url: u }))
    return u
  }
  return 'https://' + u.replace(/^\/\//, '')
}

/** One-time secret: an otpauth:// link stays as typed; a setup key loses spaces and case. */
export function normalizeTotp(raw: string): string {
  const s = raw.trim()
  if (/^otpauth:\/\//i.test(s)) return s
  const key = s.replace(/[\s-]+/g, '').toUpperCase()
  return /^[A-Z2-7]+=*$/.test(key) ? key : s // what is no setup key stays as it was typed
}

// ---- custom fields ----

/** Moves the entry at `from` to `to` in place; the field objects (and so their ids) are the same ones. */
export function moveInList<T>(list: T[], from: number, to: number): T[] {
  if (from === to || from < 0 || to < 0 || from >= list.length || to >= list.length) return list
  const [x] = list.splice(from, 1)
  list.splice(to, 0, x!)
  return list
}
export const newField = (kind: FieldKind, name = ''): Field => ({ id: newFieldId(), name, kind, value: '' })
export const defaultFieldName = (kind: FieldKind): string => t(`editor.kind.${kind}`)
/** A fresh section, empty. */
export const newSection = (name = ''): Section => ({ id: newFieldId(), name, fields: [] })
/** Every field of the item, top-level first then each section. */
export const allFields = (item: Item): Field[] => [...item.fields, ...(item.sections ?? []).flatMap((s) => s.fields)]

const MONTH = /^\d{4}-(0[1-9]|1[0-2])$/
const EMAIL = /^[^\s@]+@[^\s@]+$/
function cleanField(f: Field): Field {
  const out: Field = { ...f, name: f.name.trim() }
  if (f.kind === 'otp') out.value = normalizeTotp(f.value)
  if (f.kind === 'url') out.value = normalizeUrl(f.value)
  if (!f.requestable) delete out.requestable
  return out
}
function checkField(f: Field) {
  if (!f.value) return
  if (f.kind === 'month' && !MONTH.test(f.value)) throw new Error(t('editor.err.month', { name: f.name }))
  if (f.kind === 'email' && !EMAIL.test(f.value)) throw new Error(t('editor.err.email', { name: f.name }))
}
const keep = (f: Field) => f.name || f.value

export const normTags = (tags: string[]): string[] => {
  const seen = new Set<string>()
  return tags.map((x) => x.trim().replace(/^#/, '')).filter((x) => x && !seen.has(x.toLowerCase()) && seen.add(x.toLowerCase()))
}

/** Trim and clean a draft for saving; keeps every v2 key (flags, attachments, passkeys, unknown ones). Throws a user-facing message. */
export function prepareItem(draft: Item, now = Date.now()): Item {
  const title = draft.title.trim()
  if (!title) throw new Error(t('editor.err.title'))
  const clean = (list: Field[]) => {
    const fs = list.map(cleanField).filter(keep)
    if (fs.some((f) => !f.name)) throw new Error(t('editor.err.fieldName'))
    fs.forEach(checkField)
    return fs
  }
  const fields = clean(draft.fields)
  const urls = [...new Set(draft.urls.map(normalizeUrl).filter(Boolean))]
  const out: Item = { ...draft, v: 2, title, fields, urls, updated: now }
  if (draft.sections) out.sections = draft.sections.map((s) => ({ ...s, name: s.name.trim(), fields: clean(s.fields) }))
  if (draft.tags) out.tags = normTags(draft.tags)
  const totp = draft.totp ? normalizeTotp(draft.totp) : ''
  if (totp) out.totp = totp; else delete out.totp
  return out
}

/** `draft` becomes `next` in place (the editors hold on to the object); a key `next` does not have goes. */
export function adoptDraft(draft: Item, next: Item): void {
  for (const k of Object.keys(draft)) delete (draft as unknown as Record<string, unknown>)[k]
  Object.assign(draft, structuredClone(next))
  draft.sections ??= []
}

/** Edited since opened? `updated` does not count. */
export const isDirty = (a: Item, b: Item): boolean => JSON.stringify({ ...a, updated: 0 }) !== JSON.stringify({ ...b, updated: 0 })

// ---- flags (trash, archive, favourite, pin): item fields, encrypted like the rest ----
const touch = (item: Item, now: number, patch: Partial<Item>): Item => ({ ...item, ...patch, updated: now })
export const asTrashed = (item: Item, now = Date.now()): Item => touch(item, now, { trashed: now })
export function asRestored(item: Item, now = Date.now()): Item { const o = touch(item, now, {}); delete o.trashed; return o }
export function asArchived(item: Item, on: boolean, now = Date.now()): Item { if (on) return touch(item, now, { archived: now }); const o = touch(item, now, {}); delete o.archived; return o }
export const asFavorite = (item: Item, on: boolean, now = Date.now()): Item => touch(item, now, { favorite: on })
export const asPinned = (item: Item, on: boolean, now = Date.now()): Item => touch(item, now, { pinned: on })
/** An ssh item whose key the app made on this device (not pasted): the item view shows the "made here" callout only for these. */
export type Marked = Item & { keyOrigin?: 'generated' }

/** So `https://x.io/login/` and `x.io/login` count as the same saved site. */
const norm = (u: string) => u.trim().toLowerCase().replace(/^[a-z][a-z0-9+.-]*:\/\//, '').replace(/\/+$/, '')
export const hasUrl = (item: Item, url: string) => item.urls.some((u) => norm(u) === norm(url))
/** The item with `url` added once; the same object when the site is already saved. */
export function withUrl(item: Item, url: string, now = Date.now()): Item {
  return hasUrl(item, url) ? item : { ...item, urls: [...item.urls, url], updated: now }
}
