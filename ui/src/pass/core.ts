// PassCore: the state every area file works on (env, the wasm session, the driver, KV helpers). Area functions take it as
// their first argument; the `Pass` class in index.ts owns one.
import { API_URL, DEFAULT_AUTOLOCK_MIN, Locked, normAutoLock } from './types.ts'
import type { Env, FetchDriver, SessionLike } from './types.ts'

export class PassCore {
  session?: SessionLike
  /** Held only between a password sign-in and its second-factor step, so the sealed key can open after it. */
  pendingPassword?: string
  autoLock = DEFAULT_AUTOLOCK_MIN
  autoLockLoaded = false
  /** Why the last device registration / session sealing failed (best effort, so sign-in still succeeds). */
  deviceError?: string
  constructor(public env: Env) {}

  driver: FetchDriver = async (method, path, body, token) => {
    const r = await this.env.fetch(API_URL + path, {
      method,
      headers: {
        'content-type': 'application/json',
        ...(this.env.clientName ? { 'x-beebeeb-client': this.env.clientName } : {}),
        ...(token ? { authorization: `Bearer ${token}` } : {}),
      },
      body,
      credentials: 'omit', // the pass origin never sends or receives the api cookie
      cache: 'no-store',
    })
    return { status: r.status, body: await r.text() }
  }

  async email(): Promise<string> {
    return (await this.env.local.get(['email'])).email ?? ''
  }

  async sealedBytes(): Promise<Uint8Array | undefined> {
    const d = (await this.env.local.get(['sealed'])).sealed as { email: string; b64: string } | undefined
    if (!d || d.email !== (await this.email()).toLowerCase()) return undefined
    return Uint8Array.from(atob(d.b64), (c) => c.charCodeAt(0))
  }

  /** Call on user activity: pushes the auto-lock out. */
  touch() {
    this.env.scheduleLock(this.autoLock)
  }

  async loadAutoLock() {
    if (this.autoLockLoaded) return
    this.autoLock = normAutoLock((await this.env.local.get(['autoLockMin'])).autoLockMin)
    this.autoLockLoaded = true
  }

  dropSession() {
    this.session?.signOut()
    this.session?.free?.()
    this.session = undefined
    this.pendingPassword = undefined
    this.env.cancelLock()
  }

  /** The unlocked session, or Locked. Counts as activity. */
  s(): SessionLike {
    if (!this.session || !this.session.isUnlocked()) throw new Locked()
    this.touch()
    return this.session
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
