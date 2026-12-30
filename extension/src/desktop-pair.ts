// Worker side of the desktop link: one native-messaging port to the Pass desktop host, driven by the wasm DesktopPair
// (sans-IO; all crypto and framing are in the crate). This file moves JSON frames and applies events. It holds no key.
import { clearPending } from './broker.ts'
import type { DesktopPairLike, DesktopStatus, Env } from '../../ui/src/pass/types.ts'

export const HOST_NAME = 'io.beebeeb.pass'
export const RETRY_ALARM = 'bb-pass-desktop-retry'
export const RETRY_MINUTES = 0.5
export const UNLOCK_TIMEOUT_MS = 60_000
/** How long the no-pairing probe waits for the host to say `app_closed` before it takes the app to be running. */
export const PROBE_MS = 700
const KEY = 'desktop_pair'
/** What wasm `fromRecord` rejects with for a record that can never be used. */
const BAD_RECORD = /\b(other_account|bad_record)\b/

/** The slice of chrome.runtime.Port used here; the background wraps connectNative to this shape. */
export interface Port {
  postMessage(m: unknown): void
  disconnect(): void
  onMessage: { addListener(cb: (m: unknown) => void): void }
  /** `error` = chrome.runtime.lastError message, when the browser reported one. */
  onDisconnect: { addListener(cb: (error?: string) => void): void }
}
export interface DesktopAlarms { create(name: string, delayMinutes: number): void; clear(name: string): void }
export interface DesktopOpts {
  alarms?: DesktopAlarms
  unlockTimeoutMs?: number
  /** Drops the pending passkey/save entries; default: the session store. */
  clearPending?: () => Promise<void>
}
/** What the link needs from Pass (the real `Pass` satisfies it). */
export interface DesktopHost {
  state(): Promise<'signed-out' | 'locked' | 'unlocked' | 'not-enabled'>
  email(): Promise<string | undefined>
  lock(): Promise<void>
  signOut(): Promise<void>
  resumeFromDesktop(pair: DesktopPairLike): Promise<void>
}
export interface DesktopOps {
  start(): Promise<void>
  onAlarm(name: string): void
  /** The worker's install-time lock: never tells the app. */
  quietLock(): Promise<void>
  desktopStatus(): Promise<DesktopState>
  desktopPairStart(): Promise<{ code: string }>
  desktopPairConfirm(): Promise<'paired' | 'refused'>
  desktopPairCancel(): Promise<void>
  desktopUnpair(): Promise<void>
  unlockWithDesktop(): Promise<void>
}

interface Step { send: string[]; event?: string; code?: string; app?: string; reason?: string }
interface Waiter<T> { resolve(v: T): void; reject(e: Error): void }
/** What the popup and the page card see: the app's state, and whether its own window was opened for an unlock. */
export type DesktopState = DesktopStatus & { inWindow?: boolean }
const chromeAlarms = (): DesktopAlarms => ({
  create: (n, d) => void chrome.alarms.create(n, { delayInMinutes: d }),
  clear: (n) => void chrome.alarms.clear(n),
})

export function createDesktopPair(pass: DesktopHost, env: Env, connect: () => Port, opts: DesktopOpts = {}): DesktopOps {
  const alarms = opts.alarms ?? chromeAlarms()
  const timeoutMs = opts.unlockTimeoutMs ?? UNLOCK_TIMEOUT_MS
  // The unwrapped calls: what a received event applies, so nothing is echoed back.
  const rawLock0 = pass.lock.bind(pass)
  const dropPending = opts.clearPending ?? (() => clearPending(chrome.storage.session as unknown as Parameters<typeof clearPending>[0]))
  // The broker wraps pass.lock to clear pending plaintext, but this raw call bypasses that wrapper: clear here too.
  const rawLock = async () => { try { await rawLock0() } finally { try { await dropPending() } catch { /* best effort */ } } }
  const rawSignOut = pass.signOut.bind(pass)

  let port: Port | undefined
  let pair: DesktopPairLike | undefined
  let pairing = false
  let opened = false
  let greeted = false // a state frame after `opened` came: a second locked one means the app opened its own window
  let inWindow = false
  let app: DesktopStatus['app'] = 'closed'
  let host = true
  let browser: string | undefined
  let codeW: Waiter<{ code: string }> | undefined
  let confirmW: Waiter<'paired' | 'refused'> | undefined
  // Pending unlock requests keyed by id: a second unlockWithDesktop neither overwrites the first nor lets its timer clear it.
  const unlocks = new Map<number, Waiter<void> & { timer: ReturnType<typeof setTimeout> }>()
  let nextUnlockId = 0
  let wantUnlock = false
  let resuming = 0 // unlocks with a handoff of the app that still run: the state reads locked until they end

  const post = (json: string) => port?.postMessage(JSON.parse(json))
  const hasRecord = async () => !!(await env.local.get([KEY]))[KEY]
  const dropRecord = () => env.local.remove([KEY])

  function failWaiters(reason: string) {
    const e = new Error(reason)
    codeW?.reject(e); codeW = undefined
    confirmW?.resolve('refused'); confirmW = undefined
    for (const u of unlocks.values()) { clearTimeout(u.timer); u.reject(e) }
    unlocks.clear()
    wantUnlock = false
  }
  function close() {
    const p = port
    port = undefined; opened = false; greeted = false; inWindow = false; pairing = false
    try { pair?.free?.() } catch { /* already freed */ }
    pair = undefined
    try { p?.disconnect() } catch { /* already gone */ }
  }
  async function scheduleRetry() {
    if (await hasRecord()) alarms.create(RETRY_ALARM, RETRY_MINUTES)
  }

  function onDisconnect(p: Port, error?: string) {
    if (port !== p) return
    if (error && /not found|forbidden|not allowed/i.test(error)) host = false
    close()
    app = 'closed'
    failWaiters('app_closed')
    void scheduleRetry()
  }

  async function onFrame(p: Port, msg: unknown) {
    if (port !== p || !pair) return
    let step: Step
    try { step = JSON.parse(pair.receive(JSON.stringify(msg))) } catch { return onDisconnect(p) }
    for (const f of step.send ?? []) post(f)
    await apply(p, step)
  }

  async function apply(p: Port, s: Step) {
    switch (s.event) {
      case 'code': codeW?.resolve({ code: s.code ?? '' }); codeW = undefined; break
      case 'paired': {
        const rec = pair?.record()
        if (rec) await env.local.set({ [KEY]: rec })
        confirmW?.resolve('paired'); confirmW = undefined
        close() // the pairing connection ends; the session opens on a fresh one with the record
        await connectSession()
        break
      }
      case 'opened':
        opened = true; greeted = false; inWindow = false; app = 'locked'
        alarms.clear(RETRY_ALARM)
        if (wantUnlock) post(pair!.send('request_unlock'))
        break
      case 'state': {
        const next = (s.app as DesktopStatus['app']) ?? app
        if (!greeted) { greeted = true; app = next; break }
        app = next
        if (app === 'locked' && unlocks.size) { inWindow = true; failWaiters('in_window') }
        break
      }
      case 'unlock':
        inWindow = false
        app = 'open'
        if ((await pass.state()) === 'unlocked') { settleUnlock(); break }
        resuming++
        try { await pass.resumeFromDesktop(pair!); settleUnlock() } catch (e) { settleUnlock(e as Error) } finally { resuming-- }
        break
      case 'lock':
        app = 'locked'
        if (!resuming && unlocks.size) failWaiters('refused')
        if (resuming || (await pass.state()) === 'unlocked') await rawLock(); else await dropPending().catch(() => {})
        break
      case 'signed_out':
        app = 'signed_out'
        await dropRecord()
        close()
        await rawSignOut()
        failWaiters('signed_out')
        break
      case 'unpair':
        await dropRecord(); close(); app = 'closed'; failWaiters('unpaired')
        break
      case 'refused': {
        const reason = s.reason ?? 'refused'
        if (pairing) { codeW?.reject(new Error(reason)); codeW = undefined; confirmW?.resolve('refused'); confirmW = undefined; close() }
        else if (reason === 'unknown_pair') { await dropRecord(); close(); app = 'closed'; failWaiters(reason) }
        else failWaiters(reason)
        break
      }
      case 'app_closed':
        close(); app = 'closed'; failWaiters('app_closed'); await scheduleRetry()
        break
    }
    void p
  }

  function settleUnlock(e?: Error) {
    const all = [...unlocks.values()]
    unlocks.clear(); wantUnlock = false
    for (const w of all) { clearTimeout(w.timer); if (e) w.reject(e); else w.resolve() }
  }

  function attach(p: Port) {
    port = p
    p.onMessage.addListener((m) => void onFrame(p, m))
    p.onDisconnect.addListener((e) => onDisconnect(p, e))
  }

  /** Opens a session with the stored record. No record or no account: nothing to do. */
  async function connectSession(): Promise<void> {
    if (port) return
    const rec = (await env.local.get([KEY]))[KEY] as Uint8Array | undefined
    const email = await pass.email()
    if (!rec || !email || !env.desktopPair) return
    try { pair = await env.desktopPair.fromRecord(rec, email) } catch (e) {
      // Drop the pairing only when the record itself is bad (another account's, or unparseable). Any other failure
      // (a wasm load error, say) is transient: keep the record and retry later.
      if (BAD_RECORD.test(String((e as Error)?.message ?? e))) await dropRecord(); else await scheduleRetry()
      return
    }
    host = true
    attach(connect())
    post(pair.begin())
  }

  /** Is the app running? Opens the host port, sends nothing (so no pairing starts, nothing prompts) and waits briefly:
   * the host answers `app_closed` or drops the port when no app listens; silence means the app took the hello. */
  let probing: Promise<DesktopStatus['app']> | undefined
  function probe(): Promise<DesktopStatus['app']> {
    return probing ??= new Promise<DesktopStatus['app']>((resolve) => {
      let p: Port | undefined
      let done = false
      const end = (a: DesktopStatus['app'], err?: string) => {
        if (done) return
        done = true; clearTimeout(timer); probing = undefined
        if (err && /not found|forbidden|not allowed/i.test(err)) host = false
        try { p?.disconnect() } catch { /* already gone */ }
        resolve(a)
      }
      const timer = setTimeout(() => end('locked'), PROBE_MS)
      try {
        p = connect()
        p.onMessage.addListener((m) => { if ((m as { t?: string } | null)?.t === 'app_closed') end('closed') })
        p.onDisconnect.addListener((e) => end('closed', e))
      } catch { end('closed') }
    })
  }

  const need = <T>(): [Promise<T>, Waiter<T>] => {
    let w!: Waiter<T>
    return [new Promise<T>((resolve, reject) => { w = { resolve, reject } }), w]
  }

  // A user lock, the auto-lock alarm and a sign-out tell the app, on an open session only; a lock only when it was unlocked.
  pass.lock = async () => {
    const was = await pass.state()
    await rawLock()
    if (was === 'unlocked' && opened && pair) post(pair.send('lock'))
  }
  pass.signOut = async () => {
    try { await rawSignOut() } finally {
      if (opened && pair) post(pair.send('signed_out'))
      await dropRecord(); alarms.clear(RETRY_ALARM)
      failWaiters('signed_out'); close(); app = 'closed'
    }
  }

  return {
    start: connectSession,
    onAlarm(name) { if (name === RETRY_ALARM) void connectSession() },
    quietLock: () => rawLock(),
    async desktopStatus() {
      const paired = await hasRecord()
      if (port) return { host, app, paired, browser, inWindow }
      // Never linked and the vault is locked: nothing to ask the host; the lock screen must not wait for it.
      if (!paired && (await pass.state()) === 'locked') return { host, app: 'closed', paired, browser }
      // No session port (never paired, or the retry is pending): ask the host whether the app runs, so Pair can enable.
      if (pairing || !env.desktopPair) return { host, app: 'closed', paired, browser }
      const a = await probe()
      return { host, app: a, paired, browser }
    },
    async desktopPairStart() {
      const email = await pass.email()
      if (!email || !env.desktopPair) throw new Error('not_signed_in')
      failWaiters('cancelled'); close()
      pair = await env.desktopPair.create(email)
      pairing = true; host = true
      const [pr, w] = need<{ code: string }>()
      codeW = w
      attach(connect())
      post(pair.begin())
      return pr
    },
    async desktopPairConfirm() {
      if (!pairing || !pair) throw new Error('not_pairing')
      const [pr, w] = need<'paired' | 'refused'>()
      confirmW = w
      post(pair.confirm())
      return pr
    },
    async desktopPairCancel() { failWaiters('cancelled'); close(); void scheduleRetry() },
    async desktopUnpair() {
      if (opened && pair) post(pair.send('unpair'))
      await dropRecord(); alarms.clear(RETRY_ALARM)
      failWaiters('unpaired'); close(); app = 'closed'
    },
    async unlockWithDesktop() {
      if ((await pass.state()) === 'unlocked') return
      if (!(await hasRecord())) throw new Error('not_paired')
      const [pr, w] = need<void>()
      const id = nextUnlockId++
      const timer = setTimeout(() => {
        if (!unlocks.delete(id)) return
        if (!unlocks.size) wantUnlock = false
        w.reject(new Error('timeout'))
      }, timeoutMs)
      unlocks.set(id, { ...w, timer })
      wantUnlock = true
      if (opened && pair) post(pair.send('request_unlock'))
      else if (!port) await connectSession()
      if (!port && unlocks.has(id)) failWaiters('app_closed') // no record usable
      return pr
    },
  }
}
