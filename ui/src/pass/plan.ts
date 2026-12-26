// The plan state (ended plan): what KV keeps, what the server said, a refusal, asking the server, and a full sync after the
// plan returns. Functions only, nothing runs at top (core.ts imports from here).
import type { PassCore } from './core.ts'
import type { PlanInfo, PlanState, Vault } from './types.ts'
import { dropLists, items, noteVaults, serialise } from './items.ts'
import { emitVaultChanged, stopLive } from './live.ts'
import { planState } from './plan-state.ts'

const KEY = 'plan'
type StoredPlan = { email?: string; state?: unknown; sync_ends_at?: string | null }
const same = (a: PlanInfo | undefined, b: PlanInfo | undefined): boolean =>
  a === b || (!!a && !!b && a.state === b.state && a.syncEndsAt === b.syncEndsAt)

/** KV `plan` {email, state, sync_ends_at} into `core.plan` when its email is this one (lower case), else undefined. */
export async function loadPlan(core: PassCore, email: string): Promise<void> {
  const em = String(email ?? '').trim().toLowerCase()
  let stored: StoredPlan | undefined
  try { stored = (await core.env.local.get([KEY]))[KEY] as StoredPlan | undefined } catch { stored = undefined }
  if (stored && em && String(stored.email ?? '').trim().toLowerCase() === em)
    core.plan = { state: planState(stored.state), syncEndsAt: stored.sync_ends_at ?? null }
  else core.plan = undefined
}

/** Sets the plan state: memory at once, then KV in the background (only for the email in the KV; nothing when core.plan is
 *  another one by now). Offline stops the live socket; coming out of offline, or back to full, syncs everything. */
export function setPlan(core: PassCore, next: PlanInfo | undefined): void {
  const prev = core.plan
  if (same(prev, next)) return
  core.plan = next
  void (async () => {
    try {
      if (!next) {
        if (core.plan === undefined) await core.env.local.remove([KEY])
        return
      }
      const em = String((await core.env.local.get(['email'])).email ?? '').trim().toLowerCase()
      if (!em || !same(core.plan, next)) return
      await core.env.local.set({ [KEY]: { email: em, state: next.state, sync_ends_at: next.syncEndsAt } })
    } catch { /* best effort: the next change writes again */ }
  })()
  if (next?.state === 'offline') stopLive(core)
  if ((prev?.state === 'offline' && next?.state !== 'offline') || (prev && prev.state !== 'full' && next?.state === 'full'))
    void syncAll(core)
}

/** The server refused with a plan code. Offline wins when either says so; the same state keeps its date; another sets one
 *  with no date. `real`: the refusal came from a request (then the server is asked once, at most every 30 s). */
export function refusedBy(core: PassCore, said: 'read_only' | 'offline', real: boolean): void {
  const known = core.plan?.state
  const state: PlanState = said === 'offline' || known === 'offline' ? 'offline' : 'read_only'
  if (known !== state) setPlan(core, { state, syncEndsAt: null })
  if (real) void askPlan(core, true)
}

const lastAsk = new WeakMap<PassCore, number>()
const REFUSAL_ASK_MS = 30_000

/** Asks `GET /v1/account/plan` through the session and sets what it says; an older server answers null (unknown = full,
 *  unless a refusal just said otherwise). Any error changes nothing. `afterRefusal`: at most once in 30 seconds. */
export async function askPlan(core: PassCore, afterRefusal = false): Promise<void> {
  const s = core.session
  if (!s || !s.isSignedIn() || !s.passAccess) return
  if (afterRefusal) {
    const now = Date.now()
    if (now - (lastAsk.get(core) ?? 0) < REFUSAL_ASK_MS) return
    lastAsk.set(core, now)
  }
  let a: { state: string; sync_ends_at?: string | null } | null
  try { a = await serialise(core, () => s.passAccess!()) } catch { return }
  if (core.session !== s) return
  if (a) setPlan(core, { state: planState(a.state), syncEndsAt: a.sync_ends_at ?? null })
  else if (!afterRefusal) setPlan(core, undefined)
}

/** Asks in the background half a second from now: the first list never waits for it. */
export function askSoon(core: PassCore): void { setTimeout(() => void askPlan(core), 500) }

/** Read requests while `reading` is above 0 are let out in offline (an export after `openExport`). */
export async function withReads<T>(core: PassCore, fn: () => Promise<T>): Promise<T> {
  core.reading++
  try { return await fn() } finally { core.reading-- }
}

/** A full sync of the lists and every vault, after the plan returned or the copy was left: the cached lists go first. */
export async function syncAll(core: PassCore): Promise<void> {
  const s = core.session
  if (!s || !s.isUnlocked()) return
  dropLists(core)
  await withReads(core, async () => {
    let list: Vault[]
    try { list = (await serialise(core, () => s.listVaults())) as Vault[] } catch { return }
    if (core.session !== s) return
    noteVaults(core, list)
    for (const v of list ?? []) {
      if (core.session !== s) return
      try { await items(core, v.id) } catch { /* one vault never stops the rest */ }
      if (core.session !== s) return
      emitVaultChanged(v.id)
    }
  })
}

/** `PassApi.plan`: without `ask` no request is made (may be polled); with it the server is asked, and no answer keeps what was
 *  known. null: nobody said, so full. */
export async function planNow(core: PassCore, ask = false): Promise<PlanInfo | null> {
  if (ask) await askPlan(core)
  // Locked, and nothing loaded since this page or worker started: the state kept for this account (no request).
  if (core.plan === undefined && !core.session) {
    const em = await core.email().catch(() => '')
    if (em) await loadPlan(core, em)
  }
  return core.plan ?? null
}
