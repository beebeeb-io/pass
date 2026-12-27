// Notices a session the server ended (a password change on another device revokes every other session): while unlocked, a cheap
// authenticated read every CHECK_MS goes through `serialise`, which turns a 401 into the ended state (KV `ended`, session dropped), so
// the popup shows the locked screen's "signed out" view within a minute instead of at the first request the user makes.
// It is not user activity (it reads `core.session`, never `core.s()`), so it never pushes the auto-lock out. Offline or any other
// error changes nothing.
import { serialise } from '../../ui/src/pass/items.ts'
import type { PassCore } from '../../ui/src/pass/core.ts'
import { mayWrite } from '../../ui/src/pass/plan-state.ts'
import { askPlan } from '../../ui/src/pass/plan.ts'

export const CHECK_MS = 30_000

/** One check. True when the server refused the session (it is dropped now). */
export async function checkSession(core: PassCore): Promise<boolean> {
  const s = core.session
  if (!s || !s.isUnlocked()) return false
  // A plan that has ended: ask the server for the plan again instead of reading the vault (a read is refused there).
  if (!mayWrite(core.plan)) { await askPlan(core); return !core.session }
  try { await serialise(core, () => s.listVaults()); return false } catch {
    return !core.session // serialise dropped it on a 401; any other error leaves the session as it was
  }
}

export function createSessionCheck(ops: { core: () => PassCore; everyMs?: number }) {
  let timer: ReturnType<typeof setInterval> | undefined
  let busy = false
  const tick = async (): Promise<boolean> => {
    if (busy) return false
    busy = true
    try { return await checkSession(ops.core()) } catch { return false } finally { busy = false }
  }
  return {
    tick,
    start() { if (!timer) timer = setInterval(() => void tick(), ops.everyMs ?? CHECK_MS) },
    stop() { if (timer) clearInterval(timer); timer = undefined },
  }
}
