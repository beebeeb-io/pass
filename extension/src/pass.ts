// The one adapter between the extension UI and everything else: the wasm PassSession, the Beebeeb API and
// chrome.storage. Screens call only this file. Keys never leave it except as the session master key held in
// chrome.storage.session (memory only, cleared on lock / browser close).

export const API_URL = 'https://api.beebeeb.io'
const LOCK_ALARM = 'bb-pass-autolock'
export const DEFAULT_AUTOLOCK_MIN = 15

export type ItemType = 'login' | 'note' | 'card' | 'identity'
export interface Field { id: string; name: string; kind: string; value: string }
export interface Item {
  type: ItemType; title: string; fields: Field[]; urls: string[]; totp?: string
  notes: string; created: number; updated: number
}
export interface Vault { id: string; role: string; revision: number; name: string; icon: string }
export interface ItemRow { id: string; revision: number; item: Item }

/** Result of the OPAQUE sign-in: session token plus the 32-byte account master key. */
export interface SignInResult { userId: string; sessionToken: string; masterKey: Uint8Array }
export interface SignInError { requires2fa: true; partialToken: string }

/**
 * OPAQUE + master-key derivation live in beebeeb-core's wasm (web: lib/crypto opaqueLoginStart/Finish +
 * unlockProvenVault). The pass wasm does not export them yet, so the real provider is injected here.
 */
export interface AuthProvider {
  signIn(email: string, password: string, post: ApiPost): Promise<SignInResult>
}
export type ApiPost = (path: string, body: unknown) => Promise<any>

/** The slice of PassSession the adapter uses (lets tests run without wasm). */
export interface SessionLike {
  listVaults(): Promise<any>
  pullItems(vaultId: string, since: number): Promise<any>
  saveItem(vaultId: string, itemId: string, item: unknown, baseRevision: number): Promise<number>
  deleteItem(vaultId: string, itemId: string, baseRevision: number): Promise<number>
  free?(): void
}
export type SessionFactory = (masterKey: Uint8Array, fetchDriver: FetchDriver) => Promise<SessionLike>
export type FetchDriver = (method: string, path: string, body?: string) => Promise<{ status: number; body: string }>

export interface KV {
  get(keys: string[]): Promise<Record<string, any>>
  set(items: Record<string, any>): Promise<void>
  remove(keys: string[]): Promise<void>
}
export interface Env {
  local: KV // persistent: email, session token
  session: KV // memory only: master key
  fetch: (url: string, init?: RequestInit) => Promise<Response>
  auth: AuthProvider
  makeSession: SessionFactory
  scheduleLock(minutes: number): void
  cancelLock(): void
  writeClipboard(text: string): Promise<void>
}

const b64 = (b: Uint8Array) => btoa(String.fromCharCode(...b))
const unb64 = (s: string) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0))

export class NotSignedIn extends Error { constructor() { super('not signed in') } }
export class Locked extends Error { constructor() { super('locked') } }

export class NotWiredAuth implements AuthProvider {
  async signIn(): Promise<SignInResult> {
    throw new Error('OPAQUE sign-in is not wired: beebeeb-pass-wasm does not export the OPAQUE client yet')
  }
}

function chromeKV(area: chrome.storage.StorageArea): KV {
  return {
    get: (keys) => area.get(keys),
    set: (items) => area.set(items),
    remove: (keys) => area.remove(keys),
  }
}

async function wasmSession(masterKey: Uint8Array, driver: FetchDriver): Promise<SessionLike> {
  const mod = await import('../../crates/beebeeb-pass-wasm/pkg/beebeeb_pass_wasm.js')
  await mod.default({ module_or_path: chrome.runtime.getURL('beebeeb_pass_wasm_bg.wasm') })
  return new mod.PassSession(masterKey, driver) as unknown as SessionLike
}

export function chromeEnv(auth: AuthProvider = new NotWiredAuth()): Env {
  return {
    local: chromeKV(chrome.storage.local),
    session: chromeKV(chrome.storage.session),
    fetch: (u, i) => fetch(u, i),
    auth,
    makeSession: wasmSession,
    scheduleLock: (m) => void chrome.alarms.create(LOCK_ALARM, { delayInMinutes: Math.max(m, 1) }),
    cancelLock: () => void chrome.alarms.clear(LOCK_ALARM),
    writeClipboard: (t) => navigator.clipboard.writeText(t),
  }
}

export class Pass {
  private session?: SessionLike
  constructor(private env: Env) {}

  private async post(path: string, body: unknown, token?: string) {
    const r = await this.env.fetch(API_URL + path, {
      method: 'POST',
      headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) },
      body: JSON.stringify(body),
    })
    const text = await r.text()
    if (!r.ok) throw new Error(errMessage(text) || `request failed (${r.status})`)
    return JSON.parse(text)
  }

  /** `signed-out` → sign in; `locked` → unlock; `unlocked` → vaults. */
  async state(): Promise<'signed-out' | 'locked' | 'unlocked'> {
    const { token } = await this.env.local.get(['token'])
    if (!token) return 'signed-out'
    if (this.session) return 'unlocked'
    const { mk } = await this.env.session.get(['mk'])
    if (mk) {
      await this.open(unb64(mk), token)
      return 'unlocked'
    }
    return 'locked'
  }

  async email(): Promise<string> {
    return (await this.env.local.get(['email'])).email ?? ''
  }

  async signIn(email: string, password: string): Promise<void> {
    const res = await this.env.auth.signIn(email, password, (p, b) => this.post(p, b))
    await this.env.local.set({ token: res.sessionToken, email, userId: res.userId })
    await this.open(res.masterKey, res.sessionToken)
  }

  /** Same password check as sign-in; the master key is re-derived, never stored on disk. */
  async unlock(password: string): Promise<void> {
    const email = await this.email()
    if (!email) throw new NotSignedIn()
    const res = await this.env.auth.signIn(email, password, (p, b) => this.post(p, b))
    await this.env.local.set({ token: res.sessionToken })
    await this.open(res.masterKey, res.sessionToken)
  }

  private async open(masterKey: Uint8Array, token: string) {
    const driver: FetchDriver = async (method, path, body) => {
      const r = await this.env.fetch(API_URL + path, {
        method,
        headers: { 'content-type': 'application/json', authorization: `Bearer ${token}` },
        body,
      })
      return { status: r.status, body: await r.text() }
    }
    this.session = await this.env.makeSession(masterKey, driver)
    await this.env.session.set({ mk: b64(masterKey) })
    this.touch()
  }

  /** Call on user activity: pushes the auto-lock out. */
  touch() {
    this.env.scheduleLock(DEFAULT_AUTOLOCK_MIN)
  }

  async lock(): Promise<void> {
    this.session?.free?.()
    this.session = undefined
    this.env.cancelLock()
    await this.env.session.remove(['mk'])
  }

  async signOut(): Promise<void> {
    await this.lock()
    await this.env.local.remove(['token', 'email', 'userId'])
  }

  private s(): SessionLike {
    if (!this.session) throw new Locked()
    this.touch()
    return this.session
  }

  async vaults(): Promise<Vault[]> {
    return (await this.s().listVaults()) as Vault[]
  }

  async items(vaultId: string): Promise<ItemRow[]> {
    const r = await this.s().pullItems(vaultId, 0)
    return (r.items as any[])
      .filter((i) => !i.deleted && i.item)
      .map((i) => ({ id: i.id, revision: i.revision, item: i.item as Item }))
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

export function subtitle(item: Item): string {
  const u = item.fields.find((f) => /user|email/i.test(f.name) && f.kind !== 'hidden')
  return u?.value || item.urls[0] || item.type
}
