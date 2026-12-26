// Live sync socket. Opens `liveUrl(apiBase)?token=` while the session is unlocked, tells subscribers "vault changed" (a vault id, no
// plaintext), reconnects with backoff, refreshes every loaded vault after each (re)connect and closes on lock, sign-out and session end.
// The token is read from the host at connect time and never kept. Started by items() the first time a session lists a vault.
import type { PassCore } from './core.ts'
import { API_URL } from './types.ts'
import type { LiveBackoffMs, LiveEventInfo, LiveUrl, ParseLiveEvent } from './types.ts'

export interface WsLike {
  onopen: ((e?: unknown) => void) | null
  onmessage: ((e: { data: unknown }) => void) | null
  onclose: ((e?: unknown) => void) | null
  onerror: ((e?: unknown) => void) | null
  close(): void
}
/** What a host (web/src/env.ts, extension/src/chrome-env.ts) brings: the wasm helpers and the token its driver last sent. */
export interface LiveHost {
  wasm(): Promise<{ parseLiveEvent: ParseLiveEvent; liveBackoffMs: LiveBackoffMs; liveUrl: LiveUrl }>
  token(): string | undefined
  apiBase?: string
  webSocket?(url: string): WsLike
}
export type LiveEnv = { live?: LiveHost }

const subs = new Set<(vaultId: string) => void>()
/** Runs for every "vault changed" (a socket event, or the refresh after a (re)connect). Returns the unsubscribe. */
export function onVaultChanged(cb: (vaultId: string) => void): () => void {
  subs.add(cb)
  return () => void subs.delete(cb)
}
const usageSubs = new Set<(vaultId: string) => void>()
/** Runs for every "usage changed" socket event (an item was copied or filled elsewhere). Returns the unsubscribe. */
export function onUsageChanged(cb: (vaultId: string) => void): () => void {
  usageSubs.add(cb)
  return () => void usageSubs.delete(cb)
}
export function emitUsageChanged(vaultId: string): void {
  for (const cb of [...usageSubs]) try { cb(vaultId) } catch { /* one subscriber never stops the others */ }
}
export function emitVaultChanged(vaultId: string): void {
  for (const cb of [...subs]) try { cb(vaultId) } catch { /* one subscriber never stops the others */ }
}

/** The API base the clients hold ends in `/api` (API_URL); `liveUrl` wants the server root (it adds `/api/v1/pass/ws`). */
export const apiRoot = (base: string): string => base.replace(/\/+$/, '').replace(/\/api$/, '')

const running = new WeakMap<PassCore, () => void>()
/** Cores whose socket is open right now (set on open, cleared on close and stop): while it is, a "vault changed" event reaches us, so a cached list is current. */
const connected = new WeakSet<PassCore>()
export const isLive = (core: PassCore): boolean => connected.has(core)
const hooked = new WeakSet<PassCore>()
const STABLE_MS = 10_000

/** Idempotent per core. A no-op where the host brings no `live` or there is no WebSocket. */
/** `known` lists the vaults this unlock has loaded; the (re)connect refresh emits those. It must not call the session: a
 *  `listVaults` there holds the wasm session borrow across its request, and a load the app starts meanwhile fails ("recursive use"). */
export function ensureLive(core: PassCore, known: () => string[] = () => []): void {
  const host = (core.env as LiveEnv).live
  if (!host || running.has(core) || !core.session?.isUnlocked() || core.plan?.state === 'offline') return
  const open = host.webSocket ?? (typeof WebSocket === 'function' ? (u: string) => new WebSocket(u) as unknown as WsLike : undefined)
  if (!open) return
  if (!hooked.has(core)) { hooked.add(core); core.onLock(() => running.get(core)?.()) }
  let stopped = false
  let ws: WsLike | undefined
  let timer: ReturnType<typeof setTimeout> | undefined
  let attempt = 0
  const stop = () => {
    stopped = true
    if (timer) clearTimeout(timer)
    running.delete(core)
    connected.delete(core)
    const w = ws; ws = undefined
    if (w) { w.onopen = w.onmessage = w.onclose = w.onerror = null; try { w.close() } catch { /* already closed */ } }
  }
  running.set(core, stop)

  const retry = async (w: Awaited<ReturnType<LiveHost['wasm']>>, openedAt?: number) => {
    if (stopped) return
    if (openedAt && Date.now() - openedAt > STABLE_MS) attempt = 0
    timer = setTimeout(() => void connect(), w.liveBackoffMs(attempt++))
  }
  const connect = async () => {
    if (stopped) return
    let w: Awaited<ReturnType<LiveHost['wasm']>>
    try { w = await host.wasm() } catch { return }
    if (stopped) return
    if (!core.session?.isUnlocked()) return stop()
    const token = host.token()
    if (!token) return void retry(w)
    let openedAt: number | undefined
    let sock: WsLike
    try { sock = open(`${w.liveUrl(apiRoot(host.apiBase ?? API_URL))}?token=${encodeURIComponent(token)}`) } catch { return void retry(w) }
    ws = sock
    let done = false
    const lost = () => { connected.delete(core); if (done || stopped) return; done = true; ws = undefined; try { sock.close() } catch { /* gone */ } void retry(w, openedAt) }
    sock.onopen = () => {
      openedAt = Date.now()
      connected.add(core)
      for (const id of known()) emitVaultChanged(id) // one refresh per loaded vault after each (re)connect; a vault not loaded yet gets a full pull
    }
    sock.onmessage = (e) => {
      const ev: LiveEventInfo | null = typeof e.data === 'string' ? w.parseLiveEvent(e.data) : null
      if (ev?.kind === 'vault') emitVaultChanged(ev.vaultId)
      else if (ev?.kind === 'usage') emitUsageChanged(ev.vaultId)
    }
    sock.onclose = lost
    sock.onerror = lost
  }
  void connect()
}
/** Closes the socket of this core (the plan turned offline). Idempotent. */
export const stopLive = (core: PassCore): void => { running.get(core)?.() }
