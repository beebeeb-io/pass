// Pure rules for editing items in the popup: templates, validation, the add-URL step. No DOM, no wasm.
import type { Field, Item, ItemType } from './pass.ts'

export const CONFLICT_MSG = 'This item was changed on another device. Your edit was not saved. Reload to see the latest version.'
/** wasm rejects a stale save with `conflict:<revision>`. */
export const isConflict = (e: unknown) => /conflict:/i.test(String((e as Error)?.message ?? e))
export function mapConflict(e: unknown): Error {
  return isConflict(e) ? new Error(CONFLICT_MSG) : (e instanceof Error ? e : new Error(String(e)))
}

const TEMPLATES: Record<ItemType, [string, string][]> = {
  login: [['Username', 'text'], ['Password', 'hidden']],
  note: [],
  card: [['Cardholder', 'text'], ['Brand', 'text'], ['Number', 'hidden'], ['Expiry', 'text'], ['CVC', 'hidden']],
  identity: [['Name', 'text'], ['Email', 'text'], ['Phone', 'text'], ['Address', 'text'], ['Company', 'text']],
  password: [['Password', 'hidden']],
  custom: [],
  wifi: [['Network name (SSID)', 'text'], ['Password', 'hidden'], ['Security', 'text']],
  ssh: [['Host', 'text'], ['User', 'text'], ['Password', 'hidden'], ['Private key', 'hidden'], ['Public key', 'text'], ['Fingerprint', 'text']],
  passport: [['Full name', 'text'], ['Number', 'text'], ['Country', 'text'], ['Issued', 'text'], ['Expires', 'text']],
  driver_licence: [['Full name', 'text'], ['Number', 'text'], ['Country', 'text'], ['Issued', 'text'], ['Expires', 'text']],
  api_credential: [['Key ID', 'text'], ['Secret', 'hidden'], ['Endpoint', 'text']],
  document: [],
  passkey: [],
}
let seq = 0
export const newFieldId = () => (globalThis.crypto?.randomUUID?.() ?? `f${Date.now()}${seq++}`)

export function blankItem(type: ItemType, now = Date.now()): Item {
  return { type, title: '', urls: [], notes: '', created: now, updated: now,
    fields: TEMPLATES[type].map(([name, kind]) => ({ id: newFieldId(), name, kind, value: '' })) }
}

/** Trim and clean a draft for saving. Throws a user-facing message for an item that cannot be saved. */
export function prepareItem(draft: Item, now = Date.now()): Item {
  const title = draft.title.trim()
  if (!title) throw new Error('Give this item a title.')
  const fields: Field[] = draft.fields
    .map((f) => ({ ...f, name: f.name.trim() }))
    .filter((f) => f.name || f.value)
  if (fields.some((f) => !f.name)) throw new Error('Every field needs a name.')
  const urls = [...new Set(draft.urls.map((u) => u.trim()).filter(Boolean))]
  const out: Item = { type: draft.type, title, fields, urls, notes: draft.notes, created: draft.created, updated: now }
  const totp = draft.totp?.trim()
  if (totp) out.totp = totp
  return out
}

/** So `https://x.io/login/` and `x.io/login` count as the same saved site. */
const norm = (u: string) => u.trim().toLowerCase().replace(/^[a-z][a-z0-9+.-]*:\/\//, '').replace(/\/+$/, '')
export const hasUrl = (item: Item, url: string) => item.urls.some((u) => norm(u) === norm(url))
/** The item with `url` added once; the same object when the site is already saved. */
export function withUrl(item: Item, url: string, now = Date.now()): Item {
  return hasUrl(item, url) ? item : { ...item, urls: [...item.urls, url], updated: now }
}
