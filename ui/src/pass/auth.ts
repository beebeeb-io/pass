// Sign-in, second factor, unlock, sign-out, stale key, forget device.
// Rules that must not break: a server-proven sign-in whose password cannot open the sealed key discards `sealed` and asks
// for the phrase; a typo on unlock is rejected by the server first and never discards; `pendingPassword` dies with the
// session, a sign-out and an ended 2FA flow; sign-out leaves no key in KV and revokes once, even when the call rejects.
import { attachSnapshot } from './snapshot.ts'
import type { PassCore } from './core.ts'
import { ensureCopy, tryCopy } from './password.ts'
import { NotSignedIn } from './types.ts'
import type { Env, PassState } from './types.ts'

/** Hooks a host may add to Env (web: wasm free `revokeWithSecret`, the BroadcastChannel). Both optional, both best effort. */
type EnvX = Env & {
  revokeWithSecret?(deviceId: string, secretB64: string): Promise<void>
  broadcast?(msg: { t: 'signed-out' }): void
}
const KEY_LIST = ['ended', 'email', 'device_id', 'sealed', 'session', 'pin', 'passkey', 'snapshot', 'revoke', 'inviteEmails', 'emergencyEmails']
const SETTING_LIST = ['autoLockMin', 'theme', 'lang', 'clipSecs', 'askReveal', 'neverOffer', 'siteIcons', 'lockOnSleep', 'askMasterKey']
const stale = new WeakMap<PassCore, boolean>()
/** The password of the sign-in that just happened, only while no key is open yet (the phrase step follows). Memory only, bound to
 *  the session that proved it: a lock or sign-out drops the session and so the password; used once; 10 minutes at most. */
const HELD_MS = 10 * 60_000
const held = new WeakMap<PassCore, { pw: string; session: object; at: number }>()
function hold(core: PassCore, pw: string) {
  if (core.session && !core.session.isUnlocked()) held.set(core, { pw, session: core.session, at: Date.now() })
  else held.delete(core)
}
function peekHeld(core: PassCore): string | undefined {
  const h = held.get(core)
  return h && h.session === core.session && Date.now() - h.at < HELD_MS ? h.pw : undefined
}
const registered = new WeakSet<object>() // sessions (one token each) already bound to this device
/** The session's token changed (password change): the next registerDevice binds this device to the new one. */
export function forgetRegistered(s: object): void { registered.delete(s) }
const b64 = (b: Uint8Array) => btoa(String.fromCharCode(...b))

export async function state(core: PassCore, recheck = false): Promise<PassState> {
  await core.loadAutoLock()
  if (!core.session || !core.session.isSignedIn()) {
    // A reload or a lock drops the wasm session; `sealed` + `session` + email in KV still mean a locked device, not a signed-out one.
    // A failed refresh may have wiped the wasm session while the 403 flag stands: still not enabled, never "locked".
    if (core.session && core.notEnabled) return 'not-enabled'
    const kv = await core.env.local.get(['sealed', 'session', 'email', 'ended'])
    // `ended` (a write got a 401) keeps the locked screen, in its ended view, also after a reload.
    // A device linked by QR has `session` + `email` but no `sealed` (no password was typed): still locked; unlock falls back to a full sign-in.
    return kv.email && ((kv.sealed && (kv.session || kv.ended)) || kv.session) ? 'locked' : 'signed-out'
  }
  if (core.notEnabled && recheck) {
    await checkProducts(core, true)
    // /auth/me may list pass while the Pass routes still answer 403: probe one read-only route that needs the token only
    // (listVaults needs the key, which not-enabled dropped; emergencyList is a plain GET /v1/pass/emergency); the 403 watcher sets the flag again.
    if (!core.notEnabled) { try { await core.session.emergencyList?.() } catch { /* the watcher decides */ } }
  }
  if (core.notEnabled) { dropKeys(core); return 'not-enabled' }
  return core.session.isUnlocked() ? 'unlocked' : 'locked'
}

/** Pass is off for this account: no key may stay in memory. The token stays so "Check again" and Sign out still work. */
function dropKeys(core: PassCore) {
  const s = core.session
  if (s?.isUnlocked()) { try { (s.dropKeys ?? s.lock).call(s) } catch { /* already gone */ } }
  core.pendingPassword = undefined
  core.env.cancelLock()
}

/** Asks the account's products. Pass missing sets the flag; Pass present clears it when `clear`. Best effort: a failed
 *  call (offline, old server) changes nothing, and a server that does not report products counts as having Pass. */
async function checkProducts(core: PassCore, clear = false): Promise<void> {
  const s = core.session
  if (!s?.products) { if (clear) core.notEnabled = false; return }
  try {
    const has = (await s.products()).includes('pass')
    if (!has) core.notEnabled = true
    else if (clear) core.notEnabled = false
  } catch { /* keep what we know */ }
}

export const email = (core: PassCore): Promise<string> => core.email()

export async function signIn(core: PassCore, email: string, password: string): Promise<'signed_in' | 'second_factor'> {
  core.dropSession()
  held.delete(core)
  stale.delete(core)
  const session = core.watch(await core.env.makeSession(core.driver))
  let out: string
  try {
    out = await session.signIn(email, password)
  } catch (e) {
    session.free?.()
    throw e
  }
  core.session = session
  attachSnapshot(core)
  await core.env.local.set({ email })
  if (out === 'second_factor') {
    core.pendingPassword = password
    return out
  }
  await checkProducts(core)
  if (core.notEnabled) { dropKeys(core); return 'signed_in' }
  await openSealed(core, password)
  hold(core, password)
  return 'signed_in'
}

/** Signing in proves the password, never the key: the vaults open only from the sealed key (or the phrase).
 *  The server has accepted the password here. A sealed key it cannot open is therefore stale (the password changed
 *  elsewhere): discard it and stay signed in so the phrase screen can follow. A typo never gets this far. */
async function openSealed(core: PassCore, password: string) {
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
  if (core.session && await tryCopy(core, password)) {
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
      await core.env.local.set({ revoke: secret })
    }
  } catch (e) { errs.push('register: ' + (e instanceof Error ? e.message : String(e))) }
  try {
    if (id && s.sealSession && s.isUnlocked()) await core.env.local.set({ session: s.sealSession(id) })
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
  await checkProducts(core)
  if (core.notEnabled) return dropKeys(core)
  if (pw) { await openSealed(core, pw); hold(core, pw) }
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
  await checkProducts(core)
  if (core.notEnabled) return dropKeys(core) // closed beta: the screen shows it, the phrase was never judged
  await core.session.unlockWithRecoveryPhrase(phrase) // async in wasm (proves the key first): never overlap it with the next call
  let sealed: Uint8Array
  try {
    sealed = await core.env.sealMasterKey(phrase, password) // only after the proof; rejects an invalid phrase
  } catch (e) {
    core.session.lock()
    throw e
  }
  try {
    await core.session.listVaults() // a wrong phrase derives another key: the vault keys fail to unwrap
  } catch {
    if (core.notEnabled) return dropKeys(core) // a 403 from the Pass API is not a wrong phrase
    core.session.lock()
    throw new Error('That recovery phrase does not open this account.')
  }
  const em = (await core.email()).toLowerCase()
  await core.env.local.set({ sealed: { email: em, b64: b64(sealed) } })
  held.delete(core) // used
  stale.delete(core)
  core.touch()
  await registerDevice(core)
  ensureCopy(core, password)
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

/** Remote revoke (the token while signed in, else the stored secret), then every key leaves KV except the settings. */
export async function signOut(core: PassCore): Promise<void> {
  const env = core.env as EnvX
  const s = core.session
  try {
    // N3: the server keeps this device's PIN share and verifier until told; drop them like Settings > Remove PIN (needs the unlocked session).
    if (s?.isUnlocked() && s.pinRemove) {
      try {
        const id = (await env.local.get(['device_id'])).device_id
        if (id) await s.pinRemove(id)
      } catch { /* best effort */ }
    }
    if (s && s.isSignedIn()) await s.signOutRemote()
    else {
      const kv = await env.local.get(['device_id', 'revoke'])
      if (kv.device_id && kv.revoke && env.revokeWithSecret) await env.revokeWithSecret(kv.device_id, kv.revoke)
    }
  } catch { /* best effort: the wipe below is what protects this device */ }
  core.dropSession()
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
