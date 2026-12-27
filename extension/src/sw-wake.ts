// Keeps Chrome's MV3 service worker alive while the vault is unlocked or a sign-up or sign-in is in progress. The wasm session lives only in the worker's memory, so a worker
// that idles out (30 s without an event) drops the key: the next card says "locked" and the held lists are gone. The keep-alive alarm cannot
// prevent that (its 30 s period equals the idle limit, and an alarm wakes a NEW worker that has no session). Calling an extension API resets the
// idle timer (Chrome 110+), so in that time a tick every 20 s calls one. Locked workers are left to stop; the auto-lock alarm still locks on time.
export const HEARTBEAT_MS = 20_000

export interface HeartbeatOps {
  /** The session state (a read of memory, never the network). */
  state: () => Promise<string>
  /** A sign-up, or a sign-in that waits for its master key, lives in this worker's memory: it is kept as well. */
  signingUp?: () => boolean
  /** Any cheap extension API call, e.g. chrome.runtime.getPlatformInfo. */
  ping: () => unknown
  everyMs?: number
}

export function createHeartbeat(ops: HeartbeatOps) {
  let timer: ReturnType<typeof setInterval> | undefined
  const tick = async (): Promise<boolean> => {
    try {
      if (!ops.signingUp?.() && (await ops.state()) !== 'unlocked') return false
      await ops.ping()
      return true
    } catch { return false }
  }
  return {
    tick,
    start() { if (!timer) timer = setInterval(() => void tick(), ops.everyMs ?? HEARTBEAT_MS) },
    stop() { if (timer) clearInterval(timer); timer = undefined },
  }
}
