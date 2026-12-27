// Travel mode. State and the per-vault flag live on the server; the session (wasm) signs the calls.
import type { PassCore } from './core.ts'
import type { PassApi } from './types.ts'
import { lock, setLockReason } from './lock.ts'
import { syncAll } from './plan.ts'

export async function travelState(core: PassCore): ReturnType<PassApi['travelState']> {
  const s = core.s()
  if (!s.travelState) throw new Error('Travel mode is not available.')
  return !!(await s.travelState())
}

/** Turning it off needs the token from `stepUp(password)`; turning it on does not. */
export async function travelSet(core: PassCore, ...[on, confirmToken]: Parameters<PassApi['travelSet']>): ReturnType<PassApi['travelSet']> {
  const s = core.s()
  if (!s.travelSet) throw new Error('Travel mode is not available.')
  if (!on && !confirmToken) throw new Error('Confirm with your password to turn travel mode off.')
  await s.travelSet(on, on ? undefined : confirmToken)
  // Hidden vaults' keys and items are still in the open session. Lock drops them; the next unlock only gets the safe ones.
  if (on) { setLockReason(core, 'travel'); await lock(core) }
  // Turning it off: the server opens the reads for an hour by itself, so the lists come in again (offline: wait for it).
  else if (core.plan?.state === 'offline') await syncAll(core).catch(() => undefined)
  else void syncAll(core).catch(() => undefined)
}

export async function vaultTravelSafe(core: PassCore, ...[vaultId, safe]: Parameters<PassApi['vaultTravelSafe']>): ReturnType<PassApi['vaultTravelSafe']> {
  const s = core.s()
  if (!s.vaultTravelSafe) throw new Error('Travel mode is not available.')
  await s.vaultTravelSafe(vaultId, safe)
}
