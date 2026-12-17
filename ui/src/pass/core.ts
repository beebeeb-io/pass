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
  /** The server refused a Pass route with 403 `pass_not_enabled`: this account has no Pass yet. */
  notEnabled = false
  /** Called on every dropSession: lock, auto-lock, sign-out, a lock sent by the desktop app, a sign-out seen from another tab. */
  private lockSubs: (() => void)[] = []
  constructor(public env: Env) {}
  onLock(cb: () => void): void { this.lockSubs.push(cb) }
  /** Called on every touch (user activity or any session call): the extension worker refreshes its resume record from it. */
  private touchSubs: (() => void)[] = []
  onTouch(cb: () => void): void { this.touchSubs.push(cb) }

  driver: FetchDriver = async (method, path, body, token, _contentType, extra) => {
    const r = await this.env.fetch(API_URL + path, {
      method,
      headers: {
        'content-type': 'application/json',
        ...(this.env.clientName ? { 'x-beebeeb-client': this.env.clientName } : {}),
        ...(token ? { authorization: `Bearer ${token}` } : {}),
        ...(extra ?? {}),
      },
      body,
      credentials: 'omit', // the pass origin never sends or receives the api cookie
      cache: 'no-store',
    })
    const text = await r.text()
    if (r.status === 403 && isNotEnabled(text)) this.notEnabled = true
    return { status: r.status, body: text }
  }

  /** A host may run the session on its own driver (the web env does), past `driver` above. This wraps the session so a
   *  rejected call whose error carries the 403 `pass_not_enabled` body sets the flag the same way. */
  watch(session: SessionLike): SessionLike {
    const seen = (e: unknown) => { if (isNotEnabled(/\{.*\}/s.exec((e as Error)?.message ?? '')?.[0] ?? '')) this.notEnabled = true }
    return new Proxy(session, {
      get: (t, k) => {
        const v = Reflect.get(t, k, t)
        if (typeof v !== 'function') return v
        return (...a: unknown[]) => {
          const r = v.apply(t, a)
          if (r && typeof (r as Promise<unknown>).then === 'function') (r as Promise<unknown>).catch(seen)
          return r
        }
      },
    })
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
    for (const cb of this.touchSubs) try { cb() } catch { /* a subscriber never breaks a call */ }
  }

  async loadAutoLock() {
    if (this.autoLockLoaded) return
    this.autoLock = normAutoLock((await this.env.local.get(['autoLockMin'])).autoLockMin)
    this.autoLockLoaded = true
  }

  /** True once this page held an unlocked session and dropped it: a locked screen after that is not a reload. */
  droppedUnlocked = false
  dropSession() {
    if (this.session?.isUnlocked()) this.droppedUnlocked = true
    const s = this.session
    this.session = undefined // first: every later call is Locked, even if the wasm object is busy
    // A background request holds the wasm object (&mut self across an await): signOut/free then throw "recursive use of an
    // object". Retry until the call ends, so Lock still locks the screen and the keys go as soon as they can.
    const wipe = (n: number) => {
      let busy = false
      try { s?.signOut() } catch { busy = true }
      try { s?.free?.() } catch { busy = true }
      if (busy && n < 100) setTimeout(() => wipe(n + 1), 100)
    }
    wipe(0)
    this.pendingPassword = undefined
    this.notEnabled = false
    this.env.cancelLock()
    for (const cb of this.lockSubs) try { cb() } catch { /* one subscriber never stops the others or the lock */ }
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

/** The 403 body the server sends when Pass is off for the account. Match on the code, never the message. */
export function isNotEnabled(text: string): boolean {
  try { return JSON.parse(text)?.error === 'pass_not_enabled' } catch { return false }
}

/** A user-facing sentence for a failed call: no `auth:` prefix, no internal code. `unlock` picks the unlock wording. */
export function plainError(raw: string, unlock = false): string {
  const text = (errMessage(raw) || raw).replace(/^auth:\s*/i, '').trim()
  if (/invalid[_ ]credentials|wrong[_ ]credentials|wrong[_ ]password|unauthori[sz]ed/i.test(text))
    return unlock ? 'That password is not right. Nothing was unlocked.' : 'That email and password do not match an account. Nothing was unlocked.'
  if (/invalid recovery \w+|wrong[_ ]phrase/i.test(text)) return 'That is not a valid master key. Check the 12 words and their order.'
  if (/pin_wrong/i.test(text)) return 'Wrong PIN'
  if (/email and password are required/i.test(text)) return 'Enter your email and your password.'
  return text.replace(/_/g, ' ')
}
