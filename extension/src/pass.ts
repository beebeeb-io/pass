// The one adapter between the extension UI and everything else: the wasm PassSession, the Beebeeb API and
// chrome.storage. Screens call only this file. Keys never leave it except as the session master key held in
// chrome.storage.session (memory only, cleared on lock / browser close).

/** Production API root (includes `/api`). A dev build overrides it at build time: `BB_API_URL=http://localhost:3001/api bun run build`. */
declare const BB_API_URL: string | undefined
export const API_URL: string = typeof BB_API_URL === 'string' && BB_API_URL ? BB_API_URL : 'https://api.beebeeb.io/api'
export const LOCK_ALARM = 'bb-pass-autolock'
export const KEEPALIVE_ALARM = 'bb-pass-keepalive'
export const DEFAULT_AUTOLOCK_MIN = 15

import { fillableUrl, hostOf, urlMatches } from './detect.ts'
import { mapConflict, prepareItem, withUrl } from './edit.ts'

export type ItemType = 'login' | 'note' | 'card' | 'identity'
export interface Field { id: string; name: string; kind: string; value: string }
export interface Item {
  type: ItemType; title: string; fields: Field[]; urls: string[]; totp?: string
  notes: string; created: number; updated: number
}
export interface Vault { id: string; role: string; revision: number; name: string; icon: string }
export interface ItemRow { id: string; revision: number; item: Item }

/** The slice of the wasm PassSession the adapter uses (lets tests run without wasm). */
export interface SessionLike {
  signIn(email: string, password: string): Promise<string>
  verifySecondFactor(code: string): Promise<void>
  lock(): void
  signOut(): void
  isSignedIn(): boolean
  isUnlocked(): boolean
  unlockWithRecoveryPhrase(phrase: string): void
  unlockSealed(sealed: Uint8Array, password: string): void
  listVaults(): Promise<any>
  pullItems(vaultId: string, since: number): Promise<any>
  saveItem(vaultId: string, itemId: string, item: unknown, baseRevision: number): Promise<number>
  deleteItem(vaultId: string, itemId: string, baseRevision: number): Promise<number>
  importCommit?(vaultId: string, format: string, data: Uint8Array): Promise<any>
  free?(): void
}
/** The wasm calls this as (method, path, body, token); we add the base URL and the bearer token. */
export type FetchDriver = (method: string, path: string, body?: string, token?: string) => Promise<{ status: number; body: string }>
export type SessionFactory = (driver: FetchDriver) => Promise<SessionLike>

export interface KV {
  get(keys: string[]): Promise<Record<string, any>>
  set(items: Record<string, any>): Promise<void>
  remove(keys: string[]): Promise<void>
  /** Every stored key (used to sweep recent:* on sign-out). */
  keys?(): Promise<string[]>
}
export interface Env {
  /** Seals the master key behind the recovery phrase under the password (core, wasm). */
  sealMasterKey?(phrase: string, password: string): Promise<Uint8Array>
  local: KV // persistent: email, the never-offer list and the password-sealed master key. Never a token or a bare key.
  fetch: (url: string, init?: RequestInit) => Promise<Response>
  makeSession: SessionFactory
  scheduleLock(minutes: number): void
  cancelLock(): void
  writeClipboard(text: string): Promise<void>
  /** Password generator (wasm in the browser). Optional so tests need not provide it. */
  generate?(o: GenOptions): Promise<string>
  /** TOTP state via core's Totp (wasm). Optional so tests need not provide it. */
  totpState?(secret: string, unixSecs: number): Promise<TotpState>
  /** Dry-run of an import through core (wasm): counts and skips, nothing stored. */
  importPreview?(format: string, data: Uint8Array): Promise<ImportPreview>
  /** Nominal password entropy in bits (wasm). */
  entropy?(o: GenOptions): Promise<number>
}
export interface GenOptions { length: number; lower: boolean; upper: boolean; digits: boolean; symbols: boolean }
export interface ImportPreview { total: number; counts: Partial<Record<ItemType, number>>; skipped: { label: string; reason: string }[] }
export interface ImportResult { imported: number; failed: { label: string; reason: string }[]; preview: ImportPreview }
export type ImportFormat = '1pux' | '1password-csv' | 'bitwarden-json' | 'chrome-csv'
export const AUTOLOCK_CHOICES = [1, 5, 15, 30, 60, 240] as const
export const normAutoLock = (m: unknown): number => (AUTOLOCK_CHOICES as readonly number[]).includes(Number(m)) ? Number(m) : DEFAULT_AUTOLOCK_MIN
export const normHost = (h: string) => h.trim().toLowerCase().replace(/^[a-z][a-z0-9+.-]*:\/\//, '').replace(/\/.*$/, '').replace(/^www\./, '')
const bytesOf = (d: Uint8Array | string): Uint8Array => typeof d === 'string' ? Uint8Array.from(atob(d), (c) => c.charCodeAt(0)) : d
export const DEFAULT_GEN: GenOptions = { length: 20, lower: true, upper: true, digits: true, symbols: true }

export class NotSignedIn extends Error { constructor() { super('not signed in') } }
export class Locked extends Error { constructor() { super('locked') } }

function chromeKV(area: chrome.storage.StorageArea): KV {
  return {
    get: (keys) => area.get(keys),
    set: (items) => area.set(items),
    remove: (keys) => area.remove(keys),
    keys: async () => Object.keys(await area.get(null)),
  }
}

async function wasmSession(driver: FetchDriver): Promise<SessionLike> {
  const mod = await wasmTools()
  return mod.PassSession.signedOut(driver) as unknown as SessionLike
}

let wasmReady: Promise<typeof import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')> | undefined
function wasmTools() {
  return (wasmReady ??= (async () => {
    const mod = await import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')
    await mod.default({ module_or_path: chrome.runtime.getURL('beebeeb_pass_wasm_bg.wasm') })
    return mod
  })())
}

export function chromeEnv(): Env {
  return {
    local: chromeKV(chrome.storage.local),
    fetch: (u, i) => fetch(u, i),
    makeSession: wasmSession,
    scheduleLock: (m) => {
      void chrome.alarms.create(LOCK_ALARM, { delayInMinutes: Math.max(m, 1) })
      void chrome.alarms.create(KEEPALIVE_ALARM, { periodInMinutes: 0.5 }) // keeps the worker (and the session) alive
    },
    cancelLock: () => {
      void chrome.alarms.clear(LOCK_ALARM)
      void chrome.alarms.clear(KEEPALIVE_ALARM)
    },
    writeClipboard: (t) => navigator.clipboard.writeText(t),
    sealMasterKey: async (phrase, password) => (await wasmTools()).PassSession.sealMasterKey(phrase, password),
    totpState: async (s, t) => (await wasmTools()).totpState(s, t) as TotpState,
    importPreview: async (f, d) => (await wasmTools()).importPreview(f, d) as ImportPreview,
    entropy: async (o) => (await wasmTools()).passwordEntropy(o.length, o.lower, o.upper, o.digits, o.symbols),
    generate: async (o) => (await wasmTools()).generatePassword(o.length, o.lower, o.upper, o.digits, o.symbols),
  }
}

export type PassState = 'signed-out' | 'locked' | 'unlocked'
/** What the popup calls. `Pass` implements it in the service worker; the popup uses a message proxy. */
export interface PassApi {
  /** Extension pages only (not on the Pass class): the tab "Fill into this tab" would use, or null. */
  pickTarget?(): Promise<{ host: string; url: string } | null>
  /** Fill the login into that tab. `host` is what the user confirmed. */
  fillPick?(vaultId: string, itemId: string, host: string): Promise<void>
  state(): Promise<PassState>
  email(): Promise<string>
  /** `second_factor` → call verifySecondFactor next. */
  signIn(email: string, password: string): Promise<'signed_in' | 'second_factor'>
  verifySecondFactor(code: string): Promise<void>
  /** True when this device holds no sealed key yet: the next unlock needs the recovery phrase. */
  needsPhrase(): Promise<boolean>
  /** First unlock on this device: the recovery phrase opens the vaults; the password seals the key for later unlocks. */
  unlockWithPhrase(phrase: string, password: string): Promise<void>
  unlock(password: string): Promise<'signed_in' | 'second_factor'>
  touch(): void | Promise<void>
  lock(): Promise<void>
  signOut(): Promise<void>
  vaults(): Promise<Vault[]>
  items(vaultId: string): Promise<ItemRow[]>
  /** Current code for a secret or otpauth:// URI (core, wasm). */
  totp(secret: string): Promise<TotpState>
  /** Update an item at the revision the popup read; resolves to the new revision. A stale revision rejects with CONFLICT_MSG. */
  saveItem(vaultId: string, itemId: string, item: Item, baseRevision: number): Promise<number>
  /** Create an item (new id) and push it. */
  createItem(vaultId: string, item: Item): Promise<string>
  deleteItem(vaultId: string, itemId: string, baseRevision: number): Promise<void>
  generate(o?: GenOptions): Promise<string>
  entropy(o: GenOptions): Promise<number>
  /** Over the message bridge the bytes travel as base64. */
  importPreview(format: ImportFormat, data: Uint8Array | string): Promise<ImportPreview>
  importCommit(vaultId: string, format: ImportFormat, data: Uint8Array | string): Promise<ImportResult>
  autoLockMinutes(): Promise<number>
  setAutoLockMinutes(m: number): Promise<number>
  neverOfferList(): Promise<string[]>
  setNeverOffer(host: string, on: boolean): Promise<string[]>
}
export interface TotpState { code: string; remaining: number; period: number; digits: number }

/** Lives in the service worker only. The session (token, pass_root, vault keys) is the wasm object in memory:
 *  worker stop, lock or sign-out drops it. Nothing secret is written to chrome.storage. */
export class Pass implements PassApi {
  private session?: SessionLike
  /** Held only between a password sign-in and its second-factor step, so the sealed key can open after it. */
  private pendingPassword?: string
  private autoLock = DEFAULT_AUTOLOCK_MIN
  private autoLockLoaded = false
  constructor(private env: Env) {}

  private driver: FetchDriver = async (method, path, body, token) => {
    const r = await this.env.fetch(API_URL + path, {
      method,
      headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) },
      body,
    })
    return { status: r.status, body: await r.text() }
  }

  async state(): Promise<PassState> {
    await this.loadAutoLock()
    if (!this.session || !this.session.isSignedIn()) return 'signed-out'
    return this.session.isUnlocked() ? 'unlocked' : 'locked'
  }

  async email(): Promise<string> {
    return (await this.env.local.get(['email'])).email ?? ''
  }

  async signIn(email: string, password: string): Promise<'signed_in' | 'second_factor'> {
    this.dropSession()
    const session = await this.env.makeSession(this.driver)
    let out: string
    try {
      out = await session.signIn(email, password)
    } catch (e) {
      session.free?.()
      throw e
    }
    this.session = session
    await this.env.local.set({ email })
    if (out === 'second_factor') {
      this.pendingPassword = password
      return out
    }
    await this.openSealed(password)
    return 'signed_in'
  }

  /** Signing in proves the password, never the key: the vaults open only from the sealed key (or the phrase). */
  private async openSealed(password: string) {
    const sealed = await this.sealedBytes()
    if (sealed && this.session) {
      try { this.session.unlockSealed(sealed, password) } catch (e) { this.dropSession(); throw e }
      this.touch()
    }
  }

  private async sealedBytes(): Promise<Uint8Array | undefined> {
    const d = (await this.env.local.get(['sealed'])).sealed as { email: string; b64: string } | undefined
    if (!d || d.email !== (await this.email()).toLowerCase()) return undefined
    return Uint8Array.from(atob(d.b64), (c) => c.charCodeAt(0))
  }

  async needsPhrase(): Promise<boolean> {
    return !(await this.sealedBytes())
  }

  async verifySecondFactor(code: string): Promise<void> {
    if (!this.session) throw new NotSignedIn()
    await this.session.verifySecondFactor(code)
    const pw = this.pendingPassword
    this.pendingPassword = undefined
    if (pw) await this.openSealed(pw)
  }

  async unlockWithPhrase(phrase: string, password: string): Promise<void> {
    if (!this.session || !this.session.isSignedIn()) throw new NotSignedIn()
    if (!this.env.sealMasterKey) throw new Error('sealing unavailable')
    const sealed = await this.env.sealMasterKey(phrase, password) // rejects an invalid phrase
    this.session.unlockWithRecoveryPhrase(phrase)
    try {
      await this.session.listVaults() // a wrong phrase derives another key: the vault keys fail to unwrap
    } catch {
      this.session.lock()
      throw new Error('That recovery phrase does not open this account.')
    }
    const email = (await this.email()).toLowerCase()
    await this.env.local.set({ sealed: { email, b64: btoa(String.fromCharCode(...sealed)) } })
    this.touch()
  }

  /** Unlocking re-runs the password sign-in; the sealed key then opens. Without one, the phrase is needed first. */
  async unlock(password: string): Promise<'signed_in' | 'second_factor'> {
    const email = await this.email()
    if (!email) throw new NotSignedIn()
    return this.signIn(email, password)
  }

  /** Call on user activity: pushes the auto-lock out. */
  touch() {
    this.env.scheduleLock(this.autoLock)
  }

  private async loadAutoLock() {
    if (this.autoLockLoaded) return
    this.autoLock = normAutoLock((await this.env.local.get(['autoLockMin'])).autoLockMin)
    this.autoLockLoaded = true
  }
  async autoLockMinutes(): Promise<number> {
    await this.loadAutoLock()
    return this.autoLock
  }
  async setAutoLockMinutes(m: number): Promise<number> {
    this.autoLock = normAutoLock(m)
    this.autoLockLoaded = true
    await this.env.local.set({ autoLockMin: this.autoLock })
    if (this.session?.isUnlocked()) this.touch() // the new timeout counts from now
    return this.autoLock
  }

  async importPreview(format: ImportFormat, data: Uint8Array | string): Promise<ImportPreview> {
    if (!this.env.importPreview) throw new Error('import unavailable')
    this.s() // must be unlocked
    return this.env.importPreview(format, bytesOf(data))
  }
  async importCommit(vaultId: string, format: ImportFormat, data: Uint8Array | string): Promise<ImportResult> {
    const s = this.s()
    if (!s.importCommit) throw new Error('import unavailable')
    return (await s.importCommit(vaultId, format, bytesOf(data))) as ImportResult
  }
  async entropy(o: GenOptions): Promise<number> {
    if (!this.env.entropy) throw new Error('password generator unavailable')
    return this.env.entropy(o)
  }

  private dropSession() {
    this.session?.signOut()
    this.session?.free?.()
    this.session = undefined
    this.pendingPassword = undefined
    this.env.cancelLock()
  }

  /** Auto-lock and manual lock. The wasm session is dropped, so keys, token and cache are gone; unlock signs in again. */
  async lock(): Promise<void> {
    this.dropSession()
  }

  async signOut(): Promise<void> {
    this.dropSession()
    const recent = ((await this.env.local.keys?.()) ?? []).filter((k) => k.startsWith('recent:'))
    await this.env.local.remove(['email', 'sealed', ...recent])
  }

  private s(): SessionLike {
    if (!this.session || !this.session.isUnlocked()) throw new Locked()
    this.touch()
    return this.session
  }

  async vaults(): Promise<Vault[]> {
    return (await this.s().listVaults()) as Vault[]
  }

  async totp(secret: string): Promise<TotpState> {
    if (!this.env.totpState) throw new Error('totp unavailable')
    this.s() // a locked vault shows no codes
    return this.env.totpState(secret, Math.floor(Date.now() / 1000))
  }

  async items(vaultId: string): Promise<ItemRow[]> {
    const r = await this.s().pullItems(vaultId, 0)
    return (r.items as any[])
      .filter((i) => !i.deleted && i.item)
      .map((i) => ({ id: i.id, revision: i.revision, item: i.item as Item }))
  }

  /** Edit in the popup: clean the draft, check the one-time secret, push. */
  async saveItem(vaultId: string, itemId: string, draft: Item, baseRevision: number): Promise<number> {
    const item = prepareItem(draft)
    await this.checkTotp(item)
    try { return await this.s().saveItem(vaultId, itemId, item, baseRevision) } catch (e) { throw mapConflict(e) }
  }
  async createItem(vaultId: string, draft: Item): Promise<string> {
    const item = prepareItem(draft)
    await this.checkTotp(item)
    const id = crypto.randomUUID()
    await this.s().saveItem(vaultId, id, item, 0)
    return id
  }
  async deleteItem(vaultId: string, itemId: string, baseRevision: number): Promise<void> {
    try { await this.s().deleteItem(vaultId, itemId, baseRevision) } catch (e) { throw mapConflict(e) }
  }
  private async checkTotp(item: Item) {
    if (!item.totp || !this.env.totpState) return
    try { await this.env.totpState(item.totp, Math.floor(Date.now() / 1000)) } catch { throw new Error('That one-time code secret is not valid.') }
  }

  // ---- browser fill / save (used by the background worker for the content script) ----

  /** Logins whose saved website matches the page, across all vaults. Locked → throws Locked. */
  async matches(pageUrl: string): Promise<LoginMatch[]> {
    if (!fillableUrl(pageUrl)) return []
    const out: LoginMatch[] = []
    for (const v of await this.vaults()) {
      for (const row of await this.items(v.id)) {
        if (row.item.type === 'login' && row.item.urls.some((u) => urlMatches(u, pageUrl))) out.push({ vaultId: v.id, row })
      }
    }
    return out.sort((a, b) => a.row.item.title.localeCompare(b.row.item.title))
  }

  async allLogins(): Promise<LoginMatch[]> {
    const out: LoginMatch[] = []
    for (const v of await this.vaults()) for (const row of await this.items(v.id)) if (row.item.type === 'login') out.push({ vaultId: v.id, row })
    return out.sort((a, b) => a.row.item.title.localeCompare(b.row.item.title))
  }
  async findLogin(vaultId: string, itemId: string): Promise<LoginMatch | undefined> {
    return (await this.items(vaultId)).filter((r) => r.id === itemId && r.item.type === 'login').map((row) => ({ vaultId, row }))[0]
  }
  /** After filling a login from another site: remember this site on the item and push. */
  async addSiteTo(pageUrl: string, vaultId: string, itemId: string): Promise<void> {
    const m = await this.findLogin(vaultId, itemId)
    if (!m) throw new Error('that login no longer exists')
    const next = withUrl(m.row.item, new URL(pageUrl).origin)
    if (next === m.row.item) return
    try { await this.s().saveItem(vaultId, itemId, next, m.row.revision) } catch (e) { throw mapConflict(e) }
  }

  /** The secret to fill. Re-checks the site match, so a compromised page cannot ask for another site's login. */
  async fillData(vaultId: string, itemId: string, pageUrl: string): Promise<FillData> {
    const m = (await this.matches(pageUrl)).find((x) => x.vaultId === vaultId && x.row.id === itemId)
    if (!m) throw new Error('no matching login for this site')
    return { ...loginCreds(m.row.item) }
  }

  /** `new` → offer save, `update` → offer to change the password, `none` → nothing to do. */
  async saveDecision(pageUrl: string, username: string, password: string): Promise<SaveDecision> {
    return decideSave(await this.matches(pageUrl), username, password)
  }

  async saveLogin(pageUrl: string, username: string, password: string): Promise<void> {
    const vault = (await this.vaults())[0]
    if (!vault) throw new Error('no vault to save into')
    const host = hostOf(pageUrl)
    const now = Date.now()
    const item: Item = {
      type: 'login', title: host.replace(/^www\./, ''), urls: [new URL(pageUrl).origin], notes: '', created: now, updated: now,
      fields: [
        { id: 'username', name: 'Username', kind: 'text', value: username },
        { id: 'password', name: 'Password', kind: 'hidden', value: password },
      ],
    }
    await this.s().saveItem(vault.id, crypto.randomUUID(), item, 0)
  }

  async updatePassword(pageUrl: string, vaultId: string, itemId: string, password: string): Promise<void> {
    const m = (await this.matches(pageUrl)).find((x) => x.vaultId === vaultId && x.row.id === itemId)
    if (!m) throw new Error('no matching login for this site')
    const item: Item = { ...m.row.item, updated: Date.now(),
      fields: m.row.item.fields.map((f) => (f.id === credFields(m.row.item).pw?.id ? { ...f, value: password } : f)) }
    await this.s().saveItem(vaultId, itemId, item, m.row.revision)
  }

  async generate(o: GenOptions = DEFAULT_GEN): Promise<string> {
    if (!this.env.generate) throw new Error('password generator unavailable')
    return this.env.generate(o)
  }

  async neverOfferList(): Promise<string[]> {
    return (await this.env.local.get(['neverOffer'])).neverOffer ?? []
  }
  async setNeverOffer(host: string, on: boolean): Promise<string[]> {
    const h = normHost(host)
    if (!h) return this.neverOfferList()
    const cur = (await this.neverOfferList()).filter((x) => normHost(x) !== h)
    const next = on ? [...cur, h].sort() : cur
    await this.env.local.set({ neverOffer: next })
    return next
  }

  async copy(text: string): Promise<void> {
    this.touch()
    await this.env.writeClipboard(text)
  }
}

export function errMessage(text: string): string {
  try {
    const j = JSON.parse(text)
    return j.message ?? j.error ?? ''
  } catch {
    return ''
  }
}

// ---- pure helpers for the screens ----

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

export const TYPE_LABEL: Record<ItemType, string> = { login: 'Login', note: 'Note', card: 'Card', identity: 'Identity' }
export const GROUP_LABEL: Record<ItemType, string> = { login: 'Logins', note: 'Notes', card: 'Cards', identity: 'Identities' }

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

// ---- browser fill helpers ----

export interface LoginMatch { vaultId: string; row: ItemRow }
export interface FillData { username: string; password: string }
export type SaveDecision = { kind: 'none' } | { kind: 'new' } | { kind: 'update'; vaultId: string; itemId: string; title: string }

export function credFields(item: Item): { user?: Field; pw?: Field } {
  const user = item.fields.find((f) => f.kind !== 'hidden' && /user|e-?mail|login/i.test(f.name))
  const pw = item.fields.find((f) => f.kind === 'hidden' && /pass/i.test(f.name)) ?? item.fields.find((f) => f.kind === 'hidden')
  return { user, pw }
}
export function loginCreds(item: Item): FillData {
  const { user, pw } = credFields(item)
  return { username: user?.value ?? '', password: pw?.value ?? '' }
}

/** Same username + same password: nothing. Same username (or no username match) + new password: update. Else save new. */
export function decideSave(matches: LoginMatch[], username: string, password: string): SaveDecision {
  if (!password) return { kind: 'none' }
  const creds = matches.map((m) => ({ m, c: loginCreds(m.row.item) }))
  if (creds.some((x) => x.c.password === password && (!username || x.c.username === username))) return { kind: 'none' }
  const same = creds.find((x) => x.c.username === username) ?? (!username && creds.length === 1 ? creds[0] : undefined)
  if (same) return { kind: 'update', vaultId: same.m.vaultId, itemId: same.m.row.id, title: same.m.row.item.title }
  return { kind: 'new' }
}

/** "482913" -> "482 913" for display (copy uses the plain code). */
export const groupCode = (c: string) => (c.length === 6 ? `${c.slice(0, 3)} ${c.slice(3)}` : c.length === 8 ? `${c.slice(0, 4)} ${c.slice(4)}` : c)
