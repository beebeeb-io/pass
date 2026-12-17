// Sign-up and recovery. The steps run in core (wasm `PassSignUp`, free `recoverStart`/`recoverFinish`); this file keeps the
// in-progress object between steps, seals the master key on this device at the end, and leaves the unlocked session in core.
import { registerDevice } from './auth.ts'
import { ensureCopy } from './password.ts'
import { attachSnapshot } from './snapshot.ts'
import type { PassCore } from './core.ts'
import type { Env, FetchDriver, PassApi, SessionLike } from './types.ts'

/** The wasm sign-up object (crate `account.rs`). */
export interface SignUpLike {
  verifyEmail(code: string): Promise<void>
  resendCode?(): Promise<void>
  acceptTerms(): Promise<void>
  setPassword(password: string): Promise<void> // after confirmWords
  minLength?(): number
  /** Digits in the e-mail code: core's sign-up policy. */
  codeLength(): number
  phrase(): string
  challengePositions(): ArrayLike<number>
  confirmWords(words: string[]): void
  finish(deviceName: string): Promise<SessionLike>
  free?(): void
}
/** What the host adds to Env for this file (`web/src/env.ts`: `account: { signUpStart, recoverStart, recoverFinish }` from wasm). */
export interface AccountWasm {
  signUpStart(email: string, fetch: FetchDriver): Promise<SignUpLike>
  recoverStart(email: string, phrase: string, fetch: FetchDriver): Promise<void>
  recoverFinish(newPassword: string): Promise<SessionLike>
}

/** `signUpConfirmWords({})` rejects with this: core picks the word positions to re-type, the screen asks for them. */
export class ConfirmPositions extends Error {
  constructor(public positions: number[]) { super('positions:' + positions.join(',')) }
}

interface Flow { su?: SignUpLike; email: string; password?: string; phrase?: string; recoverPhrase?: string }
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

/** The new session is signed in and unlocked: keep it, remember the email and seal the key for later password unlocks. */
async function adopt(core: PassCore, session: SessionLike, email: string, phrase: string, password: string): Promise<string | undefined> {
  core.dropSession()
  core.session = core.watch(session)
  attachSnapshot(core)
  await core.env.local.set({ email })
  if (core.env.sealMasterKey) {
    const sealed = await core.env.sealMasterKey(phrase, password)
    await core.env.local.set({ sealed: { email: email.toLowerCase(), b64: btoa(String.fromCharCode(...sealed)) } })
  }
  core.touch()
  const note = await registerDevice(core)
  ensureCopy(core, password)
  return note
}

export async function signUpStart(core: PassCore, email: string): Promise<number> {
  const f = flow(core)
  f.su?.free?.()
  const em = email.trim()
  f.su = await account(core).signUpStart(em, core.driver)
  Object.assign(f, { email: em, password: undefined, phrase: undefined })
  return f.su.codeLength()
}
export const signUpVerifyEmail = (core: PassCore, code: string): Promise<void> => su(core).verifyEmail(code.trim())
export const signUpAcceptTerms = (core: PassCore): Promise<void> => su(core).acceptTerms()
export async function signUpSetPassword(core: PassCore, password: string): Promise<void> {
  await su(core).setPassword(password)
  flow(core).password = password
}
export const signUpMinLength = (core: PassCore): number => su(core).minLength?.() ?? 12
export async function signUpPhrase(core: PassCore): Promise<string[]> {
  const f = flow(core)
  f.phrase = su(core).phrase()
  return f.phrase.split(' ')
}
export async function signUpConfirmWords(core: PassCore, words: Record<number, string>): Promise<void> {
  const s = su(core)
  const positions = Array.from(s.challengePositions())
  if (!positions.every((p) => typeof words[p] === 'string')) throw new ConfirmPositions(positions)
  s.confirmWords(positions.map((p) => words[p]!.trim().toLowerCase()))
}
export async function signUpFinish(core: PassCore, deviceName: string): Promise<void> {
  const f = flow(core)
  const s = su(core)
  if (!f.phrase || f.password === undefined) throw new Error('sign-up not complete')
  const session = await s.finish(deviceName)
  const { email, phrase, password } = f
  flows.delete(core)
  s.free?.()
  await adopt(core, session, email, phrase, password)
}

export async function recoverStart(core: PassCore, email: string, phrase: string): Promise<void> {
  const f = flow(core)
  const p = phrase.trim().toLowerCase().split(/\s+/).join(' ')
  await account(core).recoverStart(email.trim(), p, core.driver)
  Object.assign(f, { email: email.trim(), recoverPhrase: p })
}
export async function recoverFinish(core: PassCore, newPassword: string): Promise<string | undefined> {
  const f = flow(core)
  if (!f.recoverPhrase) throw new Error('recovery not started')
  const session = await account(core).recoverFinish(newPassword)
  const { email, recoverPhrase } = f
  flows.delete(core)
  // The password is already changed: a device-registration failure must not read as a failed recovery. It stays in
  // `core.deviceError` and is returned (the done screen shows it as a notice).
  return adopt(core, session, email, recoverPhrase, newPassword)
}
