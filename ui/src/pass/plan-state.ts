// The plan state of the contract (contracts/pass-plan.md), pure: no import but types. The only place with the capability sign.
import type { PlanInfo, PlanState } from './types.ts'

/** THE sign from the contract: the server then serves the rows it holds while the plan is offline. */
export const PASS_SIGN = { 'x-beebeeb-capabilities': 'pass-offline' } as const
/** Requests under `/v1/pass` carry the sign; nothing else does. */
export const signFor = (path: string): Record<string, string> => (path.startsWith('/v1/pass/') ? PASS_SIGN : {})

/** What the person reads when the plan has ended. */
export const PLAN_LINE = { read_only: 'Read only: your plan has ended.', offline: 'Works offline: your plan has ended.' } as const

/** A change may be sent while the plan is full (or unknown: an older server, or nobody said). */
export const mayWrite = (p: PlanInfo | null | undefined): boolean => !p || p.state === 'full'

/** The `state` field of `GET /v1/account/plan`: 'full' and 'offline' as they are, everything else 'read_only'. */
export function planState(said: unknown): PlanState {
  return said === 'full' || said === 'offline' ? said : 'read_only'
}

/** A refusal of the server (only 403 with a JSON body): `pass_sync_stopped` → offline; `pass_read_only` or `pass_not_enabled`,
 *  or `was: pass_not_enabled` → read_only. All else undefined. Never looks at `message`. */
export function planRefusal(status: number, body: string): 'read_only' | 'offline' | undefined {
  if (status !== 403) return undefined
  let v: any
  try { v = JSON.parse(body) } catch { return undefined }
  if (!v || typeof v !== 'object') return undefined
  if (v.error === 'pass_sync_stopped') return 'offline'
  if (v.error === 'pass_read_only' || v.error === 'pass_not_enabled' || v.was === 'pass_not_enabled') return 'read_only'
  return undefined
}

/** The same refusal inside an error text: the crate carries the body as `http 403: {…}`. */
export function planRefusalIn(message: string): 'read_only' | 'offline' | undefined {
  const m = /http 403: (\{.*\})/s.exec(message ?? '')
  return m ? planRefusal(403, m[1]!) : undefined
}
