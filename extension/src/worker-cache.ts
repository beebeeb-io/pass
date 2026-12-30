// The worker's answer cache for the popup's and the vault tab's list reads. A popup (re)opens and asks email / vaults / items / lastUsed;
// each of those used to queue behind the worker's earlier calls (the previous popup's, still running after it closed), 500+ ms.
// Now a repeat read is answered at once from the last reply; one older than STALE_MS is refreshed once, after the page has been quiet for a moment (so a refresh
// never queues in front of a popup that is opening, and a closed popup leaves at most one refresh per read, not its whole call list).
// The cache lives for one unlock: lock, sign-out, anything that can change items, a live "vault changed" and a save from a page drop it.
import type { Sender } from './broker.ts'

export const CACHED_OPS: ReadonlySet<string> = new Set(['email', 'vaults', 'items', 'lastUsed', 'sharedItems', 'emergencyList'])
/** Reads whose only argument is `quiet` (PassApi). */
const QUIET_OPS: ReadonlySet<string> = new Set(['sharedItems', 'emergencyList'])
/** Popup ops that can change what a cached read returns (items, vaults and roles, last uses, the account): writes, lock, sign-in and sign-out, vault and member changes. Any other op (polls, settings, generators, health) leaves the cache alone. */
const CHANGING = /^(save|create|delete|move|import|restore|purge|emptyOld|attach|update|accept|decline|forget|leaveVault|remove|transfer|rename|lock$|signOut|signIn|signUp|unlock|openCopy|openExport|recover|link|markCompared|setRole|travelSet|invite|share|revoke|stepUp|setPin|enroll|emergency(Invite|Accept|Confirm|Request|Decide|Codes|Remove))/
export const REFRESH_QUIET_MS = 1500
/** A reply younger than this is served as it is; an older one is served and then refreshed (so a popup that reopens within seconds never triggers a pull). */
export const STALE_MS = 20_000

type OnMessage = (m: any, sender: Sender, send: (r: unknown) => void) => boolean
interface Entry { at: number; reply: unknown; m: any; sender: Sender; timer?: ReturnType<typeof setTimeout> }

export function createReadCache(inner: OnMessage, isPopup: (s: Sender) => boolean, opts: { refreshMs?: number; staleMs?: number } = {}) {
  const refreshMs = opts.refreshMs ?? REFRESH_QUIET_MS
  const staleMs = opts.staleMs ?? STALE_MS
  const entries = new Map<string, Entry>()
  let epoch = 0
  const clear = () => { epoch++; for (const e of entries.values()) clearTimeout(e.timer); entries.clear() }
  const stores = (key: string, m: any, sender: Sender, send: (r: unknown) => void) => {
    const at = epoch
    return (r: unknown) => {
      // An empty vault list is asked again every time: the first vault is made only when there really is none.
      const value = (r as { value?: unknown } | undefined)?.value
      const none = m.op === 'vaults' && Array.isArray(value) && !value.length
      if ((r as { ok?: boolean } | undefined)?.ok && at === epoch) {
        const old = entries.get(key)
        if (old) clearTimeout(old.timer)
        if (none) entries.delete(key)
        else entries.set(key, { at: Date.now(), reply: r, m, sender })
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
        if (QUIET_OPS.has(m.op) && m.args?.[0] === true) {
          // Asked by the page itself, to see what is new: never from the cache. Its answer is the one the next plain read gets.
          return inner(m, sender, stores(m.op + '[]', m, sender, send))
        }
        if (CACHED_OPS.has(m.op)) {
          const key = m.op + JSON.stringify(m.args ?? [])
          const hit = entries.get(key)
          if (hit) { send(hit.reply); if (Date.now() - hit.at >= staleMs) refreshLater(key); return true }
          return inner(m, sender, stores(key, m, sender, send))
        }
        if (/^record/.test(m.op)) {
          // A copy or a fill only changes the last uses: drop those, keep the vaults and items lists.
          epoch++
          for (const [k, e] of entries) if (k.startsWith('lastUsed[')) { clearTimeout(e.timer); entries.delete(k) }
        } else if (CHANGING.test(m.op)) clear()
      } else if (m && typeof m.t === 'string' && (m.t === 'save' || m.t === 'submitted' || m.t.toLowerCase().includes('card'))) clear()
      return inner(m, sender, send)
    },
    clear,
    size: () => entries.size,
  }
}
