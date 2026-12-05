// Live sync socket. Opens `liveUrl(apiBase)?token=` while the session is unlocked, tells subscribers "vault changed" (a vault id, no
// plaintext), reconnects with backoff, refreshes every vault after each (re)connect and closes on lock, sign-out and session end.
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
export function emitVaultChanged(vaultId: string): void {
  for (const cb of [...subs]) try { cb(vaultId) } catch { /* one subscriber never stops the others */ }
}

const running = new WeakMap<PassCore, () => void>()
const hooked = new WeakSet<PassCore>()
const STABLE_MS = 10_000

/** Idempotent per core. A no-op where the host brings no `live` or there is no WebSocket. */
export function ensureLive(core: PassCore): void {
  const host = (core.env as LiveEnv).live
  if (!host || running.has(core) || !core.session?.isUnlocked()) return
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
    try { sock = open(`${w.liveUrl(host.apiBase ?? API_URL)}?token=${encodeURIComponent(token)}`) } catch { return void retry(w) }
    ws = sock
    let done = false
    const lost = () => { if (done || stopped) return; done = true; ws = undefined; try { sock.close() } catch { /* gone */ } void retry(w, openedAt) }
    sock.onopen = () => {
      openedAt = Date.now()
      void (async () => { // one refresh per vault after each (re)connect; session.listVaults, not core.s(): no auto-lock touch
        try { for (const v of (await core.session!.listVaults()) as { id: string }[]) emitVaultChanged(v.id) } catch { /* next event refreshes */ }
      })()
    }
    sock.onmessage = (e) => {
      const ev: LiveEventInfo | null = typeof e.data === 'string' ? w.parseLiveEvent(e.data) : null
      if (ev?.kind === 'vault') emitVaultChanged(ev.vaultId)
    }
    sock.onclose = lost
    sock.onerror = lost
  }
  void connect()
}
