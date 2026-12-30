// Password copy (51): the server keeps the master key sealed under the account password, so a device with no usable sealed key
// (or a stale one) opens with the password alone, and a password change made here reaches every other device. Every key step is
// a wasm PassSession call; this file moves opaque blobs between the session and the KV (`sealed`). The password, a token and a
// blob are never logged and never stored beyond `sealed`.
import { registerDevice, forgetRegistered } from './auth.ts'
import type { PassCore } from './core.ts'

const b64 = (b: Uint8Array): string => { let s = ''; for (const c of b) s += String.fromCharCode(c); return btoa(s) }

async function keepSealed(core: PassCore, blob: Uint8Array): Promise<void> {
  const em = (await core.email()).toLowerCase()
  await core.env.local.set({ sealed: { email: em, b64: b64(blob) } })
}

/** After a password sign-in whose password could not open this device's sealed key (or there is none): opens the server's copy.
 *  True = the session is unlocked and the key is sealed on this device under `password` (the caller registers the device and clears
 *  the stale flag). False = no usable copy, an older server, offline or a copy that does not open: the phrase step follows as before. */
export async function tryCopy(core: PassCore, password: string): Promise<boolean> {
  const s = core.session
  if (!s?.openPasswordCopy || !s.isSignedIn()) return false
  try { if (!(await s.openPasswordCopy(password))) return false } catch { return false }
  if (core.session !== s || !s.isUnlocked()) return false // locked or signed out meanwhile: nothing is written
  // The key is open. Sealing it on this device is best effort: without it the next password unlock simply asks the server again.
  try { await keepSealed(core, s.sealUnlocked!(password)) } catch { /* the copy stays the way in */ }
  return true
}

/** After a password unlock (sign-in, local unlock, phrase with password, sign-up, recovery, device link): puts a copy on the server
 *  when it has none. Background, through the wasm queue: never delays or fails the unlock; offline it is skipped, the next password
 *  unlock tries again. PIN, passkey and desktop unlocks have no password and never call this. */
export function ensureCopy(core: PassCore, password: string): void {
  const s = core.session
  if (!s?.ensurePasswordCopy || !password) return
  void (async () => {
    try { await s.ensurePasswordCopy!(password) } catch (e) {
      const code = e instanceof Error ? e.message.replace(/[0-9a-f]{8}-[0-9a-f-]{27}/gi, '…').replace(/[^\s@]+@[^\s@]+/g, '…') : ''
      console.warn('password copy not stored:', code)
    }
  })()
}

/** Changes the account password here. Core's codes pass through unchanged and a failed change leaves `sealed` as it was.
 *  Resolves whether the other sessions ended (undefined: the server did not say). The
 *  new blob becomes `sealed`, the device is registered on the new session (the server keeps its PIN only when the device is
 *  bound to it) and `session` is re-sealed. A registration failure afterwards is a notice in `core.deviceError`, never an error. */
export async function changePassword(core: PassCore, current: string, next: string, signOutOthers: boolean): Promise<boolean | undefined> {
  const s = core.s()
  if (!s.changePassword) throw new Error('change password unavailable')
  const { sealed, othersEnded } = await s.changePassword(current, next, signOutOthers)
  try { await keepSealed(core, sealed) } catch (e) { core.deviceError = 'seal: ' + (e instanceof Error ? e.message : String(e)); return othersEnded }
  try {
    forgetRegistered(s)
    await registerDevice(core)
  } catch (e) { core.deviceError = 'register: ' + (e instanceof Error ? e.message : String(e)) }
  core.touch() // 44: the worker makes its resume record again from the touch
  return othersEnded
}
