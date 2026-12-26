// Emptying Trash after 30 days, by the one rule of every app (crates/beebeeb-pass/src/trash.rs, through wasm). What this browser
// saw in Trash and the time it counted (item ids and times, no names) is kept in the KV and erased at sign-out (auth.ts KEY_LIST).
import type { PassCore } from './core.ts'
import { serialise, wrote } from './items.ts'
import { mayWrite } from './plan-state.ts'
import { serverNow } from './server-time.ts'
import { bytesOf, Locked } from './types.ts'
import type { ErasedItem, SessionLike } from './types.ts'

const KEY = 'trash_watch'
const DAY = 24 * 3600_000
const RUN_MS = 3600_000
const AGAIN_MS = 5 * 60_000 // after a full batch (there may be more) or an error
const BATCH = 50 // TRASH_ERASE_MAX in the crate
/** Per session, so per unlock: when the rule may run next. */
const next = new WeakMap<SessionLike, number>()

const b64 = (b: Uint8Array): string => { let s = ''; for (const c of b) s += String.fromCharCode(c); return btoa(s) }
const clockWrong = (): boolean => { const s = serverNow(); return s !== undefined && Math.abs(s - Date.now()) > DAY }

/** Erases what has been in Trash for 30 days, once per unlock and at most about once an hour after that; the caller may ask more
 *  often. `keep`: ids that must stay (open in the editor). Resolves to what was erased. Never counts as activity (not core.s()). */
export async function emptyOldTrash(core: PassCore, keep: string[]): Promise<ErasedItem[]> {
  const s = core.session
  if (!s?.isUnlocked()) throw new Locked()
  if (!s.emptyOldTrash || performance.now() < (next.get(s) ?? 0)) return []
  next.set(s, performance.now() + RUN_MS)
  const account = async () => (await core.email()).toLowerCase()
  const run = async (): Promise<ErasedItem[]> => {
    if (core.session !== s) return []
    if (mayWrite(core.plan) && clockWrong()) await serialise(core, () => s.listVaults()) // the last answer may be old: ask once more
    if (mayWrite(core.plan) && clockWrong()) return [] // this computer's clock is off by more than a day: nothing is counted with it
    const email = await account()
    const kept = (await core.env.local.get([KEY]))[KEY] as { email: string; b64: string } | undefined
    const watch = kept?.email === email ? bytesOf(kept.b64) : undefined
    const r = await serialise(core, () => s.emptyOldTrash!(watch, Date.now(), serverNow(), keep))
    // Not after a sign-out or a change of account in the meantime, here or in another tab.
    if (core.session === s && (await account()) === email) await core.env.local.set({ [KEY]: { email, b64: b64(r.watch) } })
    wrote(core, ...new Set(r.erased.map((e) => e.vaultId)))
    if (r.erased.length >= BATCH) next.set(s, performance.now() + AGAIN_MS)
    return r.erased
  }
  // One tab at a time: read, count and write belong together.
  const locks = typeof navigator === 'undefined' ? undefined : navigator.locks
  try { return locks ? await locks.request('bb-pass-trash', run) : await run() } catch (e) { next.set(s, performance.now() + AGAIN_MS); throw e }
}
