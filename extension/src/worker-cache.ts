// The worker's answer cache for the popup's and the vault tab's list reads. A popup (re)opens and asks email / vaults / items / lastUsed;
// each of those used to queue behind the worker's earlier calls (the previous popup's, still running after it closed), 500+ ms.
// Now a repeat read is answered at once from the last reply and refreshed once, after the page has been quiet for a moment (so a refresh
// never queues in front of a popup that is opening, and a closed popup leaves at most one refresh per read, not its whole call list).
// The cache lives for one unlock: lock, sign-out, anything that can change items, a live "vault changed" and a save from a page drop it.
import type { Sender } from './broker.ts'

export const CACHED_OPS: ReadonlySet<string> = new Set(['email', 'vaults', 'items', 'lastUsed'])
/** Popup ops that can change what a cached read returns (items, vaults and roles, last uses, the account): writes, lock, sign-in and sign-out, vault and member changes. Any other op (polls, settings, generators, health) leaves the cache alone. */
const CHANGING = /^(save|create|delete|move|import|restore|purge|attach|update|accept|decline|forget|leave|remove|transfer|rename|lock$|signOut|signIn|signUp|unlock|recover|link|record|markCompared|setRole|invite|share|revoke|stepUp|setPin|enroll)/
export const REFRESH_QUIET_MS = 1500

type OnMessage = (m: any, sender: Sender, send: (r: unknown) => void) => boolean
interface Entry { reply: unknown; m: any; sender: Sender; timer?: ReturnType<typeof setTimeout> }

export function createReadCache(inner: OnMessage, isPopup: (s: Sender) => boolean, opts: { refreshMs?: number } = {}) {
  const refreshMs = opts.refreshMs ?? REFRESH_QUIET_MS
  const entries = new Map<string, Entry>()
  let epoch = 0
  const clear = () => { epoch++; for (const e of entries.values()) clearTimeout(e.timer); entries.clear() }
  const stores = (key: string, m: any, sender: Sender, send: (r: unknown) => void) => {
    const at = epoch
    return (r: unknown) => {
      if ((r as { ok?: boolean } | undefined)?.ok && at === epoch) {
        const old = entries.get(key)
        if (old) clearTimeout(old.timer)
        entries.set(key, { reply: r, m, sender })
      }
      send(r)
    }
  }
  const refreshLater = (key: string) => {
    const e = entries.get(key)
    if (!e) return
    clearTimeout(e.timer) // one pending refresh per read, pushed back while the popup keeps asking
    e.timer = setTimeout(() => {
      if (entries.get(key) !== e) return
      e.timer = undefined
      inner(e.m, e.sender, stores(key, e.m, e.sender, () => undefined))
    }, refreshMs)
  }
  return {
    onMessage(m: any, sender: Sender, send: (r: unknown) => void): boolean {
      if (m && m.t === 'popup' && typeof m.op === 'string') {
        if (!isPopup(sender)) return inner(m, sender, send)
        if (CACHED_OPS.has(m.op)) {
          const key = m.op + JSON.stringify(m.args ?? [])
          const hit = entries.get(key)
          if (hit) { send(hit.reply); refreshLater(key); return true }
          return inner(m, sender, stores(key, m, sender, send))
        }
        if (CHANGING.test(m.op)) clear()
      } else if (m && typeof m.t === 'string' && (m.t === 'save' || m.t === 'submitted' || m.t.toLowerCase().includes('card'))) clear()
      return inner(m, sender, send)
    },
    clear,
    size: () => entries.size,
  }
}
