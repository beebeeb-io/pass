// Password health and the breach check. Every classification and hash runs in core (wasm); only a 5-character SHA-1
// prefix of a password ever leaves the device.
import type { PassCore } from './core.ts'
import type { HealthReport, PassApi } from './types.ts'

type Flag = string | { item_id?: string; itemId?: string }
const idOf = (f: Flag): string => (typeof f === 'string' ? f : f.item_id ?? f.itemId ?? '')

/** Syncs, then flags item ids per category. The wasm report carries `{vault_id, item_id}`; the UI finds the vault itself. */
export async function healthReport(core: PassCore, vaultIds: string[]): Promise<HealthReport> {
  const s = core.s()
  if (!s.healthReport) throw new Error('health check unavailable')
  const r = (await s.healthReport(vaultIds)) as unknown as Record<string, Flag[] | Flag[][] | undefined>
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
