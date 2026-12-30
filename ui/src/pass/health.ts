// Password health and the breach check. Every classification and hash runs in core (wasm); only a 5-character SHA-1
// prefix of a password ever leaves the device.
import type { PassCore } from './core.ts'
import { Locked } from './types.ts'
import type { HealthReport, PassApi, SessionLike } from './types.ts'
import { inSlot } from './items.ts'

type Flag = string | { item_id?: string; itemId?: string }
const idOf = (f: Flag): string => (typeof f === 'string' ? f : f.item_id ?? f.itemId ?? '')

/** The wasm report carries `{vault_id, item_id}` per flag; the UI finds the vault itself. */
function report(raw: unknown): HealthReport {
  const r = raw as Record<string, Flag[] | Flag[][] | undefined>
  const list = (k: string) => ((r[k] ?? []) as Flag[]).map(idOf).filter(Boolean)
  return {
    weak: list('weak'),
    reused: ((r.reused ?? []) as Flag[][]).map((g) => g.map(idOf).filter(Boolean)).filter((g) => g.length > 1),
    http: list('http'),
    missing2fa: list('missing2fa').concat(list('missing_2fa')),
    old: list('old'),
    breached: list('breached'),
    breachUnavailable: (r as { breach_unavailable?: unknown }).breach_unavailable === true,
  }
}

/** A lock or a sign-out came in between: there is no answer then, also not when the vault is open again by now. */
const still = (core: PassCore, s: SessionLike): void => { if (core.session !== s) throw new Locked() }

/** Syncs, then flags item ids per category, without the breaches. Not in a slot: in the extension's worker this call already runs in the queue. */
export async function healthLocal(core: PassCore, vaultIds: string[]): Promise<HealthReport> {
  const s = core.s()
  if (!s.healthStart) throw new Error('health check unavailable')
  const run = await s.healthStart(vaultIds)
  try { still(core, s); return report(run.local()) } finally { try { run.free?.() } catch { /* gone */ } }
}

/** The check that runs now, per session: a second ask for the same vaults gets its answer. */
const running = new WeakMap<SessionLike, { key: string; p: Promise<HealthReport> }>()

/** The same with the breaches. Only reading the vaults takes a turn in the queues; the lookups run beside them. */
export async function healthReport(core: PassCore, vaultIds: string[], again = false): Promise<HealthReport> {
  const s = core.s()
  if (!s.healthStart) throw new Error('health check unavailable')
  const key = JSON.stringify(vaultIds)
  const now = running.get(s)
  if (now?.key === key) return now.p
  const entry = { key, p: check(core, s, vaultIds, again) }
  running.set(s, entry)
  try { return await entry.p } finally { if (running.get(s) === entry) running.delete(s) }
}
async function check(core: PassCore, s: SessionLike, vaultIds: string[], again: boolean): Promise<HealthReport> {
  const run = await inSlot(async () => { still(core, s); return s.healthStart!(vaultIds) })
  try { const r = await run.finish(again); still(core, s); return report(r) } finally { try { run.free?.() } catch { /* gone */ } }
}

/** How many known breaches hold this password (0 = none). */
export async function breachCheck(core: PassCore, password: string): Promise<number> {
  const s = core.s()
  if (!s.breachCheck) throw new Error('breach check unavailable')
  return s.breachCheck(password)
}

export async function strength(core: PassCore, password: string): ReturnType<PassApi['strength']> {
  const f = core.env.tools?.strength
  if (!f) throw new Error('strength check unavailable')
  return f(password)
}
