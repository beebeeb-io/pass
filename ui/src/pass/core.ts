// PassCore: the state every area file works on (env, the wasm session, the driver, KV helpers). Area functions take it as
// their first argument; the `Pass` class in index.ts owns one.
import { API_URL, DEFAULT_AUTOLOCK_MIN, Locked, normAutoLock } from './types.ts'
import type { Env, FetchDriver, PassHooks, PlanInfo, SessionLike } from './types.ts'
import { noteServerTime } from './server-time.ts'
import { noteRefusal, tooMany, withWait } from '../rate-limit.ts'
import { PLAN_LINE, mayWrite, planRefusal, planRefusalIn, signFor } from './plan-state.ts'
import { askPlan, refusedBy } from './plan.ts'

const SIGN_OUT = '/v1/auth/logout'
const PLAN = '/v1/account/plan'
/** The vault never waits longer than this for the question about the plan. */
const PLAN_WAIT_MS = 15_000
const BREACH = '/v1/pass/breach/'
/** Nor for one breach lookup: the health report ends its check at the first that fails, and says that it did not finish. */
const BREACH_WAIT_MS = 10_000
/** Nor a sign-out for the server's answer: this device is emptied then, whatever the server says. */
const SIGN_OUT_WAIT_MS = 10_000

/** One signal that ends when either does (`AbortSignal.any` is missing in an older Safari). */
function either(a: AbortSignal, b: AbortSignal): AbortSignal {
  const c = new AbortController()
  for (const s of [a, b]) { if (s.aborted) c.abort(); else s.addEventListener('abort', () => c.abort(), { once: true }) }
  return c.signal
}

/** A change the person asked for. Not the ones Pass sends by itself (this device, the PIN, the resume share, the usage log, a proof). */
const CHANGE = /\/v1\/(pass\/(vaults(?!\/[^/]+\/usage)|send|emergency|shared-items|settings|invites(?!\/[^/]+\/finish)|devices\/[^/]+\/revoke)|account\/|auth\/(change-password|logout-all))/

type Ask = <T>(path: string, token: string | undefined, ask: (signal?: AbortSignal) => Promise<T>, method?: string) => Promise<T>
/** Stops the running requests of a session that was dropped: wasm holds the opened keys for as long as one runs. `session()` makes the
 *  wrapper of one session's driver, with one AbortController. After a stop that driver sends nothing more, except the request that ends the session on
 *  the server. A driver with nothing on its way is left alone: it can belong to the session that comes next (a sign-up).
 *  `stop()` is true when it stopped a change of the person. */
export function requestStops(): { session(): Ask; stop(): boolean } {
  const busy = new Set<AbortController>()
  let changes = 0
  return {
    session() {
      const own = new AbortController()
      let n = 0
      return async (path, token, ask, method = 'GET') => {
        const limit = path === PLAN ? AbortSignal.timeout(PLAN_WAIT_MS) : path === SIGN_OUT ? AbortSignal.timeout(SIGN_OUT_WAIT_MS)
          : path.startsWith(BREACH) ? AbortSignal.timeout(BREACH_WAIT_MS) : undefined
        if (!token || path === SIGN_OUT) return ask(limit)
        const change = method !== 'GET' && CHANGE.test(path) ? 1 : 0
        busy.add(own); n++; changes += change
        try { return await ask(limit ? either(own.signal, limit) : own.signal) } finally { changes -= change; if (!--n) busy.delete(own) }
      }
    },
    stop() { const cut = changes > 0; for (const c of [...busy]) c.abort(); return cut },
  }
}

export class PassCore {
  session?: SessionLike
  /** Held only between a password sign-in and its second-factor step, so the sealed key can open after it. */
  pendingPassword?: string
  autoLock = DEFAULT_AUTOLOCK_MIN
  autoLockLoaded = false
  /** Why the last device registration / session sealing failed (best effort, so sign-in still succeeds). */
  deviceError?: string
  /** The plan state from the server or a refusal: undefined = nobody said, so full. Kept across a lock. */
  plan?: PlanInfo
  /** A change was on its way when the server ended the session. Until the vault opens again. */
  lostWrite = false
  /** A lock stopped a change that was on its way: nobody knows whether the server took it. Until the vault opens again. */
  cutWrite = false
  /** Exports being made now, and whether a lock stopped one. Until the vault opens again. */
  exporting = 0
  cutExport = false
  /** An import runs, or waits for the server's write limit. A lock drops what is left of it. */
  importWaiting = false
  /** A lock stopped an import: the rest of the file did not come in. Until the vault opens again. */
  cutImport = false
  /** The person is signing out here: a refusal from the server is no "signed out elsewhere" then. */
  leaving = false
  /** Goes up with every lock and sign-out. An unlock or a sign-in that began before one opens nothing after it. */
  drops = 0
  /** The stored `session` blob this page wrote or opened from: another tab may have replaced it since. */
  stored?: Uint8Array
  private stops = requestStops()
  /** Pull requests that did not get an answer (no answer, or answered offline): the pull after them is not live. */
  missed = 0
  /** Above 0 while read requests are let out in offline (an export after `openExport`). */
  reading = 0
  /** Called on every dropSession: lock, auto-lock, sign-out, a lock sent by the desktop app, a sign-out seen from another tab. */
  private lockSubs: (() => void)[] = []
  constructor(public env: Env) { this.env.passHooks = this.hooks }
  onLock(cb: () => void): void { this.lockSubs.push(cb) }
  /** Called on every touch (user activity or any session call): the extension worker refreshes its resume record from it. */
  private touchSubs: (() => void)[] = []
  onTouch(cb: () => void): void { this.touchSubs.push(cb) }

  /** Around every request of a session. `env.passHooks = this.hooks` in the constructor: a host with its own driver (web) calls them too. */
  readonly hooks: PassHooks = {
    before: (method, path) => { // offline: nothing syncs. The crate then serves the rows it holds
      if (this.plan?.state !== 'offline' || this.reading > 0 || method !== 'GET' || !PULL.test(path)) return undefined
      this.missed++
      return { status: 403, body: '{"error":"pass_sync_stopped"}' }
    },
    after: (method, path, status, text) => { // status 0: no answer
      const ok = status >= 200 && status < 300
      if (method === 'GET' && PULL.test(path) && !ok) this.missed++
      const said = planRefusal(status, text)
      if (said) refusedBy(this, said, true)
      else if (ok && method !== 'GET' && /\/items\//.test(path) && !mayWrite(this.plan)) void askPlan(this, true) // a change went through: paid again
    },
  }

  /** A driver for one session: every read makes a new one, so a drop stops only what that session asked. */
  get driver(): FetchDriver {
    const ask = this.stops.session()
    return ((method: string, path: string, body?: string | Uint8Array, token?: string, contentType?: unknown, extra?: Record<string, string>) =>
      ask(path, token, (signal) => this.request(signal, method, path, body, token, contentType, extra), method)) as FetchDriver
  }

  /** A `contentType` means a binary call (attachments): the body is a Uint8Array and the answer comes back as `bytes`. */
  private request = async (
    signal: AbortSignal | undefined,
    method: string,
    path: string,
    body?: string | Uint8Array,
    token?: string,
    contentType?: unknown,
    extra?: Record<string, string>,
  ): Promise<{ status: number; body: string; bytes?: Uint8Array }> => {
    const held = this.hooks.before(method, path)
    if (held) return held
    let r: Response
    try {
      r = await this.env.fetch(API_URL + path, {
        method,
        headers: {
          'content-type': contentType ? String(contentType) : 'application/json',
          ...(this.env.clientName ? { 'x-beebeeb-client': this.env.clientName } : {}),
          ...signFor(path),
          ...(token ? { authorization: `Bearer ${token}` } : {}),
          ...(extra ?? {}),
        },
        body: body as BodyInit | undefined,
        credentials: 'omit', // the pass origin never sends or receives the api cookie
        cache: 'no-store',
        signal,
      })
    } catch (e) {
      this.hooks.after(method, path, 0, '')
      throw e
    }
    noteServerTime(r)
    const bytes = contentType ? new Uint8Array(await r.arrayBuffer()) : undefined
    const text = !bytes ? await r.text() : r.status >= 400 ? new TextDecoder().decode(bytes) : ''
    noteRefusal(r.status, text)
    this.hooks.after(method, path, r.status, text)
    return bytes ? { status: r.status, body: '', bytes } : { status: r.status, body: text }
  }

  /** A host may run the session on its own driver (the web env does), past `driver` above. This wraps the session so a
   *  rejected call whose error carries a 403 plan body sets the flag the same way. A rate limit that lost the
   *  server's time on its way through the crate gets it back (rate-limit.ts). */
  watch(session: SessionLike): SessionLike {
    const seen = (e: unknown) => {
      const said = planRefusalIn((e as Error)?.message ?? '')
      if (said) refusedBy(this, said, false)
    }
    return new Proxy(session, {
      get: (t, k) => {
        const v = Reflect.get(t, k, t)
        if (typeof v !== 'function') return v
        return (...a: unknown[]) => {
          const since = Date.now()
          const r = v.apply(t, a)
          if (!r || typeof (r as Promise<unknown>).then !== 'function') return r
          return (r as Promise<unknown>).catch((e) => { seen(e); throw withWait(e, since) })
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
    this.drops++
    const open = !!this.session?.isUnlocked()
    if (open) this.droppedUnlocked = true
    const s = this.session
    this.session = undefined // first: every later call is Locked, even if the wasm object is busy
    const cut = [this.stops.stop(), this.env.abortRequests?.()].includes(true)
    if (this.importWaiting && open && !this.leaving) this.cutImport = true
    else if (cut && open && !this.leaving) this.cutWrite = true
    this.importWaiting = false
    if (this.exporting && open && !this.leaving) this.cutExport = true
    // A call that has not ended yet holds the wasm object (&mut self across an await): signOut then throws "recursive use of an
    // object". Retry until it worked, so Lock still locks the screen and the keys go as soon as they can. `free` only after that: on a
    // busy object it gives the pointer away, and the next try has nothing left to empty.
    const wipe = (n: number) => {
      try { s?.signOut() } catch (e) {
        if (!/null pointer/i.test(String((e as Error)?.message ?? e))) setTimeout(() => wipe(n + 1), n < 100 ? 100 : 1000)
        return
      }
      try { s?.free?.() } catch { /* already gone */ }
    }
    wipe(0)
    this.pendingPassword = undefined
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

const PULL = /^\/v1\/pass\/vaults(\/[^/]+\/(items|usage))?(\?|$)/ // lists only: the list of shared items goes out too; history, files and members go out and get the server's own answer

/** A user-facing sentence for a failed call: no `auth:` prefix, no internal code. `unlock` picks the unlock wording. */
export function plainError(raw: string, unlock = false): string {
  const limited = tooMany(raw)
  if (limited) return limited
  const said = planRefusalIn(raw) ?? planRefusal(403, raw.trim())
  if (said) return PLAN_LINE[said]
  if (/^auth:\s*(server|protocol|opaque_unavailable)\b/.test(raw) || /^\s*http 5\d\d\b/i.test(raw)) return "Beebeeb can't do that right now. Try again in a minute."
  if (/^network\b|failed to fetch|networkerror|load failed|network request failed|fetch failed/i.test(raw)) return 'You are offline. Try again when you are back online.'
  if (raw === 'locked') return 'Pass is locked.'
  const text = (errMessage(raw) || raw).replace(/^auth:\s*/i, '').trim()
  if (/invalid[_ ]credentials|wrong[_ ]credentials|wrong[_ ]password|unauthori[sz]ed/i.test(text))
    return unlock ? 'That password is not right. Nothing was unlocked.' : 'That email and password do not match an account. Nothing was unlocked.'
  if (/invalid recovery \w+|invalid master key|wrong[_ ](phrase|words)/i.test(text)) return 'That is not a valid master key. Check the 12 words and their order.'
  if (/pin_wrong/i.test(text)) return 'Wrong PIN'
  if (/partial_token_expired/.test(text)) return 'That took too long. Go back and enter your password again.'
  if (/email and password are required/i.test(text)) return 'Enter your email and your password.'
  if (/[{}]/.test(text) || /\bhttp\s*\d{3}\b/i.test(text)) return 'Something went wrong. Try again.'
  return text.replace(/_/g, ' ')
}
