// Sign-in, second factor, unlock, sign-out, stale key, forget device.
// Rules that must not break: a server-proven sign-in whose password cannot open the sealed key discards `sealed` and asks
// for the phrase; a typo on unlock is rejected by the server first and never discards; `pendingPassword` dies with the
// session, a sign-out and an ended 2FA flow; sign-out leaves no key in KV and revokes once, even when the call rejects.
import { attachSnapshot } from './snapshot.ts'
import type { PassCore } from './core.ts'
import { ensureCopy, tryCopy } from './password.ts'
import { Locked, NotSignedIn } from './types.ts'
import type { Env, PassState, SessionLike } from './types.ts'
import { askPlan, askSoon, loadPlan } from './plan.ts'
import { planRefusalIn } from './plan-state.ts'

/** Hooks a host may add to Env (web: wasm free `revokeWithSecret`, the BroadcastChannel). All optional, all best effort. */
type EnvX = Env & {
  revokeWithSecret?(deviceId: string, secretB64: string): Promise<void>
  broadcast?(msg: { t: 'signed-out' }): void
  /** Another account took this device over (extension: the desktop pairing of the first one ends). */
  accountLeft?(): void
  /** A signed-in session now waits for its master key (extension: the worker that holds it must stay). */
  keepAwake?(): void
}
const KEY_LIST = ['ended', 'email', 'device_id', 'sealed', 'session', 'pin', 'passkey', 'snapshot', 'plan', 'revoke', 'inviteEmails', 'emergencyEmails', 'trash_watch']
const SETTING_LIST = ['autoLockMin', 'theme', 'lang', 'clipSecs', 'neverOffer', 'siteIcons', 'lockOnSleep']
const stale = new WeakMap<PassCore, boolean>()
/** The password of the sign-in that just happened, only while no key is open yet (the phrase step follows). Memory only, bound to
 *  the session that proved it: a lock or sign-out drops the session and so the password; used once; 10 minutes at most. */
const HELD_MS = 10 * 60_000
const held = new WeakMap<PassCore, { pw: string; session: object; at: number }>()
function hold(core: PassCore, pw: string) {
  if (!core.session || core.session.isUnlocked()) return void held.delete(core)
  held.set(core, { pw, session: core.session, at: Date.now() })
  ;(core.env as EnvX).keepAwake?.()
}
function peekHeld(core: PassCore): string | undefined {
  const h = held.get(core)
  return h && h.session === core.session && Date.now() - h.at < HELD_MS ? h.pw : undefined
}
/** Signed in with a password and waiting for the 12 words, for as long as that password is held. */
export const awaitsKey = (core: PassCore): boolean => peekHeld(core) !== undefined
const registered = new WeakSet<object>() // sessions (one token each) already bound to this device
/** The session's token changed (password change): the next registerDevice binds this device to the new one. */
export function forgetRegistered(s: object): void { registered.delete(s) }
const b64 = (b: Uint8Array) => btoa(String.fromCharCode(...b))

export async function state(core: PassCore, recheck = false): Promise<PassState> {
  await core.loadAutoLock()
  if (!core.session || !core.session.isSignedIn()) {
    // A reload or a lock drops the wasm session; `sealed` + `session` + email in KV still mean a locked device, not a signed-out one.
    const kv = await core.env.local.get(['sealed', 'session', 'email', 'ended'])
    // `ended` (a write got a 401) keeps the locked screen, in its ended view, also after a reload.
    // A device linked by QR has `session` + `email` but no `sealed` (no password was typed): still locked; unlock falls back to a full sign-in.
    return kv.email && ((kv.sealed && (kv.session || kv.ended)) || kv.session) ? 'locked' : 'signed-out'
  }
  if (recheck) await askPlan(core)
  return core.session.isUnlocked() ? 'unlocked' : 'locked'
}

/** No key may stay in memory (the words did not open, or the vaults did not open). The token stays, so Sign out and a new try still work. */
function dropKeys(core: PassCore) {
  const s = core.session
  if (s?.isUnlocked()) { try { (s.dropKeys ?? s.lock).call(s) } catch { /* already gone */ } }
  core.pendingPassword = undefined
  core.env.cancelLock()
}

export const email = (core: PassCore): Promise<string> => core.email()

/** A sign-in that a lock or a sign-out overtook: its token ends on the server too, and nothing of it stays here. */
function discard(s: SessionLike): void {
  const gone = () => { try { s.signOut(); s.free?.() } catch { /* already gone */ } }
  void (async () => s.signOutRemote())().then(gone, gone)
}

export async function signIn(core: PassCore, email: string, password: string): Promise<'signed_in' | 'second_factor'> {
  core.dropSession()
  held.delete(core)
  stale.delete(core)
  const at = core.drops
  const session = core.watch(await core.env.makeSession(core.driver))
  let out: string
  try {
    out = await session.signIn(email, password)
  } catch (e) {
    session.free?.()
    throw e
  }
  if (core.drops !== at) { discard(session); throw new Locked() }
  core.session = session
  attachSnapshot(core)
  await leaveOther(core, email)
  await loadPlan(core, email)
  if (core.drops !== at) throw new Locked()
  await core.env.local.set({ email })
  if (out === 'second_factor') {
    core.pendingPassword = password
    return out
  }
  await openSealed(core, password)
  hold(core, password)
  askSoon(core)
  return 'signed_in'
}

/** Signing in proves the password, never the key: the vaults open only from the sealed key (or the phrase).
 *  The server has accepted the password here. A sealed key it cannot open is therefore stale (the password changed
 *  elsewhere): discard it and stay signed in so the phrase screen can follow. A typo never gets this far. */
async function openSealed(core: PassCore, password: string) {
  const at = core.drops
  const sealed = await core.sealedBytes()
  let opened = false
  if (sealed && core.session) { try { core.session.unlockSealed(sealed, password); opened = true } catch { /* stale: the server copy next */ } }
  if (opened) {
    core.touch()
    await registerDevice(core)
    ensureCopy(core, password)
    return
  }
  // No sealed key here, or it does not open: the server's copy (password change made elsewhere, new device) before the phrase step.
  const copied = !!core.session && await tryCopy(core, password)
  if (core.drops !== at) throw new Locked()
  if (copied) {
    stale.delete(core)
    core.touch()
    await registerDevice(core)
    return
  }
  if (sealed && core.session) {
    await core.env.local.remove(['sealed'])
    stale.set(core, true)
  }
}

/** Registers this device on every new session token (the server rebinds the device to it; a 401 then sign-in is a new token),
 *  once per session (revoke secret, base64 string) and seals the session token for reloads (`session`, raw bytes:
 *  the form lock.ts reads). Best effort for the user, never silent: the cause lands in `core.deviceError` and is returned. */
export async function registerDevice(core: PassCore): Promise<string | undefined> {
  const s = core.session
  core.deviceError = undefined
  if (!s) return undefined
  core.lostWrite = core.cutWrite = core.cutExport = core.cutImport = false
  try { await core.env.local.remove(['ended']) } catch { /* best effort */ }
  const errs: string[] = []
  let id: string | undefined
  try {
    const kv = await core.env.local.get(['device_id', 'revoke'])
    id = kv.device_id ?? globalThis.crypto.randomUUID()
    if (!kv.device_id) await core.env.local.set({ device_id: id })
    if (s.registerDevice && !registered.has(s)) {
      const secret = b64(await s.registerDevice(id!))
      registered.add(s)
      if (core.session !== s && (await core.env.local.get(['device_id'])).device_id !== id) return undefined // signed out meanwhile: nothing goes back
      await core.env.local.set({ revoke: secret })
    }
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e)
    if (!planRefusalIn(msg)) errs.push('register: ' + msg) // a plan refusal is no error: the device is bound as far as the server lets it
  }
  try {
    if (id && s.sealSession && s.isUnlocked()) {
      const blob = s.sealSession(id)
      await core.env.local.set({ session: blob })
      core.stored = blob
    }
  } catch (e) { errs.push('seal: ' + (e instanceof Error ? e.message : String(e))) }
  core.deviceError = errs.length ? errs.join('; ') : undefined
  return core.deviceError
}

export async function needsPhrase(core: PassCore): Promise<boolean> {
  if (await core.sealedBytes()) return false
  // A device linked by QR holds `session` + `email` but never a `sealed` key. While its session is dropped (a lock, a reload) the
  // normal lock screen is right (PIN, passkey, Touch ID; the password path falls back to a full sign-in). Once that sign-in is
  // live and still has no key, the phrase is what is missing.
  if (!core.session?.isSignedIn()) {
    const kv = await core.env.local.get(['session', 'email'])
    if (kv.session && kv.email) return false
  }
  return true
}

/** Does this 2FA failure leave the partial sign-in alive, so the next code can still open the vault? Only the partial
 *  session being gone (401 / expired / not signed in) ends it. */
export function keepsPendingPassword(err: unknown): boolean {
  if (err instanceof NotSignedIn) return false
  const m = String((err as Error)?.message ?? err ?? '')
  if (/code|invalid|wrong|otp/i.test(m) && !/expired/i.test(m)) return true // a wrong code, even as a 401
  return !/\b401\b|unauthori[sz]ed|expired|not[_ -]?signed[_ -]?in|session[_ -]?(ended|gone|invalid)/i.test(m)
}

export async function verifySecondFactor(core: PassCore, code: string): Promise<void> {
  if (!core.session) throw new NotSignedIn()
  try {
    await core.session.verifySecondFactor(code)
  } catch (e) {
    // Only a definite end of the flow drops the password; a wrong code, 429, offline, 5xx or a timeout may be retried.
    if (!keepsPendingPassword(e)) core.pendingPassword = undefined
    throw e
  }
  const pw = core.pendingPassword
  core.pendingPassword = undefined
  if (pw) { await openSealed(core, pw); hold(core, pw) }
  askSoon(core)
}

/** A failed unlock with the words: only the keys go. The sign-in and its held password wait for the next try, so the worker
 *  stays awake for them (dropKeys also cancels that). */
function keepSignIn(core: PassCore): void {
  dropKeys(core)
  if (peekHeld(core) !== undefined) (core.env as EnvX).keepAwake?.()
}

/** The server ended this session (a 401; wasm then answers `wrong_state` to everything): drop it, so every screen signs in again
 *  instead of trying a dead one. Any other error comes back as it is. */
function orEnded(core: PassCore, e: unknown): unknown {
  if (!/wrong[_ ]state|\bhttp 401\b/i.test((e as Error)?.message ?? '')) return e
  held.delete(core)
  core.dropSession()
  return new NotSignedIn()
}

export async function unlockWithPhrase(core: PassCore, phrase: string, password: string): Promise<void> {
  if (!core.session || !core.session.isSignedIn()) throw new NotSignedIn()
  // An empty password means "the one just typed at sign-in", held here; none held: the caller asks for it.
  if (!password) {
    const pw = peekHeld(core)
    if (!pw) { held.delete(core); throw new Error('password_needed') }
    password = pw
  }
  if (!core.env.sealMasterKey) throw new Error('sealing unavailable')
  // async in wasm (proves the key first): never overlap it with the next call
  try { await core.session.unlockWithRecoveryPhrase(phrase) } catch (e) { throw orEnded(core, e) }
  let sealed: Uint8Array
  try {
    sealed = await core.env.sealMasterKey(phrase, password) // only after the proof; rejects an invalid phrase
  } catch (e) {
    keepSignIn(core)
    throw e
  }
  try {
    await core.session.listVaults()
  } catch (e) {
    // The words are proved by now, so this is never "wrong words". A plan refusal closes nothing: the unlock goes on, the key
    // is sealed. Any other error: only the keys go, the sign-in stays for the next try.
    const msg = e instanceof Error ? e.message : String(e)
    if (!planRefusalIn(msg)) {
      keepSignIn(core)
      throw orEnded(core, e)
    }
  }
  const em = (await core.email()).toLowerCase()
  await core.env.local.set({ sealed: { email: em, b64: b64(sealed) } })
  held.delete(core) // used
  stale.delete(core)
  core.touch()
  await registerDevice(core)
  ensureCopy(core, password)
  askSoon(core)
}

/** Unlocking re-runs the password sign-in; the sealed key then opens. Without one, the phrase is needed first. */
export async function unlock(core: PassCore, password: string): Promise<'signed_in' | 'second_factor'> {
  const em = await core.email()
  if (!em) throw new NotSignedIn()
  return signIn(core, em, password)
}

/** Auto-lock and manual lock. The wasm session is dropped, so keys, token and cache are gone; unlock signs in again. */
export async function lock(core: PassCore): Promise<void> {
  held.delete(core)
  core.dropSession()
}

/** This device was locked on another account than `email`, which the server has just accepted: that account is signed out here.
 *  Call it before the first record of the new account is written. `email` itself is overwritten, not removed: removing it also
 *  drops the live token (signOutClears), which is the new account's by now. */
export async function leaveOther(core: PassCore, email: string): Promise<void> {
  const env = core.env as EnvX
  const kv = await env.local.get(['email', 'device_id', 'revoke'])
  const was = String(kv.email ?? '').trim().toLowerCase()
  if (!was || was === email.trim().toLowerCase()) return
  if (kv.device_id && kv.revoke && env.revokeWithSecret) void env.revokeWithSecret(kv.device_id, kv.revoke).catch(() => undefined)
  const recent = ((await env.local.keys?.()) ?? []).filter((k) => k.startsWith('recent:'))
  await env.local.remove([...KEY_LIST.filter((k) => k !== 'email'), ...recent])
  try { env.accountLeft?.() } catch { /* best effort */ }
  try { env.broadcast?.({ t: 'signed-out' }) } catch { /* no other tab to tell */ }
}

/** Remote revoke (the token while signed in, else the stored secret), then every key leaves KV except the settings. */
export async function signOut(core: PassCore): Promise<void> {
  core.leaving = true
  core.drops++ // now, not after the server's answer
  try { await endHere(core) } finally { core.leaving = false; core.lostWrite = core.cutWrite = core.cutExport = core.cutImport = false }
}
/** `p`, or an error after `ms`: a server that does not answer never keeps the vault open here. */
export async function within<T>(ms: number, p: Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined
  try { return await Promise.race([p, new Promise<never>((_ok, no) => { timer = setTimeout(() => no(new Error('network: no answer')), ms) })]) } finally { clearTimeout(timer) }
}
const ANSWER_MS = 5000
async function endHere(core: PassCore): Promise<void> {
  const env = core.env as EnvX
  const s = core.session
  try {
    // N3: the server keeps this device's PIN share and verifier until told; drop them like Settings > Remove PIN (needs the unlocked session).
    if (s?.isUnlocked() && s.pinRemove) {
      try {
        const id = (await env.local.get(['device_id'])).device_id
        if (id) await within(ANSWER_MS, s.pinRemove(id))
      } catch { /* best effort */ }
    }
    let told = false
    // It is not queued: a call that is running holds the session, and the stored secret ends it then.
    if (s && s.isSignedIn()) try { await s.signOutRemote(); told = true } catch { /* below */ }
    if (!told) {
      const kv = await env.local.get(['device_id', 'revoke'])
      if (kv.device_id && kv.revoke && env.revokeWithSecret) await within(ANSWER_MS, env.revokeWithSecret(kv.device_id, kv.revoke))
    }
  } catch { /* best effort: the wipe below is what protects this device */ }
  core.dropSession()
  core.plan = undefined
  held.delete(core)
  stale.delete(core)
  const recent = ((await env.local.keys?.()) ?? []).filter((k) => k.startsWith('recent:'))
  await env.local.remove([...KEY_LIST, ...recent])
  try { env.broadcast?.({ t: 'signed-out' }) } catch { /* no other tab to tell */ }
}

/** Sign out remotely, then drop email, sealed key and the device settings too. */
export async function forgetDevice(core: PassCore): Promise<void> {
  await signOut(core)
  await core.env.local.remove(SETTING_LIST)
  core.autoLockLoaded = false
}

export async function staleKey(core: PassCore): Promise<boolean> { return stale.get(core) === true }
