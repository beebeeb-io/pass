// Sign-in, second factor, unlock, sign-out. Task 11 fills the rest (stale key, forget device).
import type { PassCore } from './core.ts'
import { NotSignedIn } from './types.ts'
import type { PassState } from './types.ts'

export async function state(core: PassCore): Promise<PassState> {
  await core.loadAutoLock()
  if (!core.session || !core.session.isSignedIn()) return 'signed-out'
  return core.session.isUnlocked() ? 'unlocked' : 'locked'
}

export const email = (core: PassCore): Promise<string> => core.email()

export async function signIn(core: PassCore, email: string, password: string): Promise<'signed_in' | 'second_factor'> {
  core.dropSession()
  const session = await core.env.makeSession(core.driver)
  let out: string
  try {
    out = await session.signIn(email, password)
  } catch (e) {
    session.free?.()
    throw e
  }
  core.session = session
  await core.env.local.set({ email })
  if (out === 'second_factor') {
    core.pendingPassword = password
    return out
  }
  await openSealed(core, password)
  return 'signed_in'
}

/** Signing in proves the password, never the key: the vaults open only from the sealed key (or the phrase). */
async function openSealed(core: PassCore, password: string) {
  const sealed = await core.sealedBytes()
  if (sealed && core.session) {
    try { core.session.unlockSealed(sealed, password) } catch (e) { core.dropSession(); throw e }
    core.touch()
  }
}

export async function needsPhrase(core: PassCore): Promise<boolean> {
  return !(await core.sealedBytes())
}

export async function verifySecondFactor(core: PassCore, code: string): Promise<void> {
  if (!core.session) throw new NotSignedIn()
  await core.session.verifySecondFactor(code)
  const pw = core.pendingPassword
  core.pendingPassword = undefined
  if (pw) await openSealed(core, pw)
}

export async function unlockWithPhrase(core: PassCore, phrase: string, password: string): Promise<void> {
  if (!core.session || !core.session.isSignedIn()) throw new NotSignedIn()
  if (!core.env.sealMasterKey) throw new Error('sealing unavailable')
  const sealed = await core.env.sealMasterKey(phrase, password) // rejects an invalid phrase
  core.session.unlockWithRecoveryPhrase(phrase)
  try {
    await core.session.listVaults() // a wrong phrase derives another key: the vault keys fail to unwrap
  } catch {
    core.session.lock()
    throw new Error('That recovery phrase does not open this account.')
  }
  const em = (await core.email()).toLowerCase()
  await core.env.local.set({ sealed: { email: em, b64: btoa(String.fromCharCode(...sealed)) } })
  core.touch()
}

/** Unlocking re-runs the password sign-in; the sealed key then opens. Without one, the phrase is needed first. */
export async function unlock(core: PassCore, password: string): Promise<'signed_in' | 'second_factor'> {
  const em = await core.email()
  if (!em) throw new NotSignedIn()
  return signIn(core, em, password)
}

/** Auto-lock and manual lock. The wasm session is dropped, so keys, token and cache are gone; unlock signs in again. */
export async function lock(core: PassCore): Promise<void> {
  core.dropSession()
}

export async function signOut(core: PassCore): Promise<void> {
  core.dropSession()
  const recent = ((await core.env.local.keys?.()) ?? []).filter((k) => k.startsWith('recent:'))
  await core.env.local.remove(['email', 'sealed', ...recent])
}

export async function forgetDevice(_core: PassCore): Promise<void> { throw new Error('not implemented') }
export async function staleKey(_core: PassCore): Promise<boolean> { throw new Error('not implemented') }
