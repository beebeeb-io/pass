// Sign-up and recovery. The steps run in core (wasm `PassSignUp`, free `recoverStart`/`recoverFinish`); this file keeps the
// in-progress object between steps, seals the master key on this device at the end, and leaves the unlocked session in core.
import { leaveOther, registerDevice } from './auth.ts'
import { ensureCopy } from './password.ts'
import { attachSnapshot } from './snapshot.ts'
import { askSoon, loadPlan } from './plan.ts'
import { withWait } from '../rate-limit.ts'
import type { PassCore } from './core.ts'
import type { Env, FetchDriver, PassApi, SessionLike } from './types.ts'

/** The wasm sign-up object (crate `account.rs`). */
export interface SignUpLike {
  verifyEmail(code: string): Promise<void>
  resendCode?(): Promise<void>
  acceptTerms(): Promise<void>
  setPassword(password: string): Promise<void> // after acknowledgeSaved
  minLength?(): number
  /** Digits in the e-mail code: core's sign-up policy. */
  codeLength(): number
  phrase(): string
  /** The "I have saved it" tick; needs `phrase()` first, and the words are gone after it. */
  acknowledgeSaved(): void
  finish(deviceName: string): Promise<SessionLike>
  free?(): void
}
/** What the host adds to Env for this file (`web/src/env.ts`: `account: { signUpStart, recoverStart, recoverFinish }` from wasm). */
export interface AccountWasm {
  signUpStart(email: string, fetch: FetchDriver): Promise<SignUpLike>
  recoverStart(email: string, phrase: string, fetch: FetchDriver): Promise<void>
  recoverFinish(newPassword: string): Promise<SessionLike>
  /** Drops the recovery in progress and its words. */
  recoverForget?(): Promise<void>
}

interface Flow { su?: SignUpLike; email: string; password?: string; phrase?: string; recoverPhrase?: string; recoverTimer?: ReturnType<typeof setTimeout> }
const flows = new WeakMap<PassCore, Flow>()
const flow = (core: PassCore): Flow => { let f = flows.get(core); if (!f) { f = { email: '' }; flows.set(core, f) } return f }
const account = (core: PassCore): AccountWasm => {
  const a = (core.env as Env & { account?: AccountWasm }).account
  if (!a) throw new Error('sign-up unavailable')
  return a
}
const su = (core: PassCore): SignUpLike => {
  const s = flow(core).su
  if (!s) throw new Error('sign-up not started')
  return s
}

/** These calls run outside `core.watch`: a rate limit gets the server's time back here. */
async function timed<T>(run: () => Promise<T>): Promise<T> {
  const since = Date.now()
  try { return await run() } catch (e) { throw withWait(e, since) }
}

/** The new session is signed in and unlocked: keep it, remember the email and seal the key for later password unlocks. */
async function adopt(core: PassCore, session: SessionLike, email: string, phrase: string, password: string): Promise<string | undefined> {
  core.dropSession()
  core.session = core.watch(session)
  attachSnapshot(core)
  await leaveOther(core, email)
  await loadPlan(core, email)
  await core.env.local.set({ email })
  if (core.env.sealMasterKey) {
    const sealed = await core.env.sealMasterKey(phrase, password)
    await core.env.local.set({ sealed: { email: email.toLowerCase(), b64: btoa(String.fromCharCode(...sealed)) } })
  }
  core.touch()
  const note = await registerDevice(core)
  ensureCopy(core, password)
  askSoon(core)
  return note
}

export async function signUpStart(core: PassCore, email: string): Promise<number> {
  const f = flow(core)
  const em = email.trim()
  const next = await timed(() => account(core).signUpStart(em, core.driver))
  // Only now: when a new code could not be sent, the sign-up in progress still works.
  try { f.su?.free?.() } catch { /* a call on it is still running */ }
  f.su = next
  recoverForget(core)
  Object.assign(f, { email: em, password: undefined, phrase: undefined })
  return f.su.codeLength()
}
export const signUpVerifyEmail = (core: PassCore, code: string): Promise<void> => timed(() => su(core).verifyEmail(code.trim()))
export const signUpAcceptTerms = (core: PassCore): Promise<void> => timed(() => su(core).acceptTerms())
export async function signUpSetPassword(core: PassCore, password: string): Promise<void> {
  await timed(() => su(core).setPassword(password))
  flow(core).password = password
}
export const signUpMinLength = (core: PassCore): number => su(core).minLength?.() ?? 12
export async function signUpPhrase(core: PassCore): Promise<string[]> {
  const f = flow(core)
  f.phrase = su(core).phrase()
  return f.phrase.split(' ')
}
/** The person ticked that the master key is saved: opens the password step. */
export async function signUpAcknowledgeSaved(core: PassCore): Promise<void> {
  su(core).acknowledgeSaved()
}
export async function signUpFinish(core: PassCore, deviceName: string): Promise<void> {
  const f = flow(core)
  const s = su(core)
  if (!f.phrase || f.password === undefined) throw new Error('sign-up not complete')
  const { email, phrase, password } = f
  let session: SessionLike
  // The sign-up is used up either way: its words and password do not stay behind.
  try { session = await timed(() => s.finish(deviceName)) } finally { flows.delete(core); s.free?.() }
  await adopt(core, session, email, phrase, password)
}

/** The proven words wait for the new password this long at most. The recovery page proves them again when they are gone. */
const RECOVER_HELD_MS = 10 * 60_000
const forgetsOnLock = new WeakSet<PassCore>()
/** Drops the recovery in progress: its words are the whole account, so they never outlive a lock, a sign-out or the recovery. */
function recoverForget(core: PassCore): void {
  const f = flows.get(core)
  if (!f?.recoverPhrase) return
  clearTimeout(f.recoverTimer)
  f.recoverPhrase = undefined
  void account(core).recoverForget?.().catch(() => undefined)
}

export async function recoverStart(core: PassCore, email: string, phrase: string): Promise<void> {
  const f = flow(core)
  const p = phrase.trim().toLowerCase().split(/\s+/).join(' ')
  await timed(() => account(core).recoverStart(email.trim(), p, core.driver))
  clearTimeout(f.recoverTimer)
  Object.assign(f, { email: email.trim(), recoverPhrase: p, recoverTimer: setTimeout(() => recoverForget(core), RECOVER_HELD_MS) })
  if (!forgetsOnLock.has(core)) { forgetsOnLock.add(core); core.onLock(() => recoverForget(core)) }
}
export async function recoverFinish(core: PassCore, newPassword: string): Promise<string | undefined> {
  const f = flow(core)
  const { email, recoverPhrase } = f
  if (!recoverPhrase) throw new Error('recovery not started')
  let session: SessionLike
  try { session = await timed(() => account(core).recoverFinish(newPassword)) } catch (e) {
    // The password is changed and two-factor asks for a sign-in: the words are not needed here any more.
    if (/sign_in_required|no_session_token/.test((e as Error)?.message ?? '')) recoverForget(core)
    throw e
  }
  clearTimeout(f.recoverTimer)
  flows.delete(core)
  // The password is already changed: a device-registration failure must not read as a failed recovery. It stays in
  // `core.deviceError` and is returned (the done screen shows it as a notice).
  return adopt(core, session, email, recoverPhrase, newPassword)
}
