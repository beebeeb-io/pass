// Unlock with the paired Pass desktop app. The handoff (master key + token) sits inside the wasm DesktopPair; this file only
// moves opaque blobs between the session and the KV, like the PIN and passkey paths. No crypto here.
import type { PassCore } from './core.ts'
import { adopt, endSession, lockedSession, opened, persistSession, SessionEnded } from './lock.ts'
import type { DesktopPairLike } from './types.ts'

/** The stored session did not open: sign in to Pass in this browser once. */
export class OwnSessionUnopened extends Error { constructor() { super('own_session_unopened') } }
const unopened = (e: unknown): boolean => /own_session_unopened/i.test(e instanceof Error ? e.message : String(e))
const ended = (e: unknown): boolean => /session_ended/i.test(e instanceof Error ? e.message : String(e))

/** The extension's own stored `session` must open under the handed master key; it is never replaced by the app's token. Only with
 *  no stored session does wasm adopt the app's token. `other_account` and `no_handoff` leave the Pass locked and the KV unchanged;
 *  `session_ended` and `own_session_unopened` (the stored session did not open) drop `session`, so the next unlock is a full sign-in
 *  (`OwnSessionUnopened` tells the UI to say so). */
export async function resumeFromDesktop(core: PassCore, pair: DesktopPairLike): Promise<void> {
  const at = core.drops
  const email = await core.email()
  if (!email) throw new Error('not_signed_in')
  const kv = await core.env.local.get(['session', 'device_id'])
  core.stored = kv.session as Uint8Array | undefined
  let deviceId = kv.device_id as string | undefined
  if (!deviceId) {
    deviceId = crypto.randomUUID()
    await core.env.local.set({ device_id: deviceId })
  }
  const s = await lockedSession(core)
  if (!s.resumeFromDesktop) throw new Error('resumeFromDesktop unavailable')
  try {
    await opened(core, at, s, () => s.resumeFromDesktop!(pair, core.stored, deviceId!, email))
  } catch (e) {
    if (unopened(e)) { await endSession(core, 'unopened'); throw new OwnSessionUnopened() }
    if (ended(e)) { await endSession(core); throw new SessionEnded() }
    throw e
  }
  await adopt(core, s)
  await persistSession(core)
}
