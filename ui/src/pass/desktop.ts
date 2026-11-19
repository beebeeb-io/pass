// Unlock with the paired Pass desktop app. The handoff (master key + token) sits inside the wasm DesktopPair; this file only
// moves opaque blobs between the session and the KV, like the PIN and passkey paths. No crypto here.
import type { PassCore } from './core.ts'
import { adopt, endSession, lockedSession, persistSession, SessionEnded } from './lock.ts'
import type { DesktopPairLike } from './types.ts'

const ended = (e: unknown): boolean => /session_ended/i.test(e instanceof Error ? e.message : String(e))

/** The extension's own stored `session` is used when it opens under the handed master key (else wasm adopts the app's token).
 *  `other_account` and `no_handoff` leave the Pass locked and the KV unchanged; `session_ended` drops `session` (full sign-in). */
export async function resumeFromDesktop(core: PassCore, pair: DesktopPairLike): Promise<void> {
  const email = await core.email()
  if (!email) throw new Error('not_signed_in')
  const kv = await core.env.local.get(['session', 'device_id'])
  let deviceId = kv.device_id as string | undefined
  if (!deviceId) {
    deviceId = crypto.randomUUID()
    await core.env.local.set({ device_id: deviceId })
  }
  const s = await lockedSession(core)
  if (!s.resumeFromDesktop) throw new Error('resumeFromDesktop unavailable')
  try {
    await s.resumeFromDesktop(pair, kv.session as Uint8Array | undefined, deviceId, email)
  } catch (e) {
    if (ended(e)) { await endSession(core); throw new SessionEnded() }
    throw e
  }
  await adopt(core, s)
  await persistSession(core)
}
