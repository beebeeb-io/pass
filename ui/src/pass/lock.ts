// Lock, unlock (password / PIN / passkey), PIN and passkey enrolment. Every key step is a wasm PassSession call; this file
// only moves opaque blobs between the session and the KV (`sealed`, `session`, `pin`, `passkey`, `device_id`).
import type { PassCore } from './core.ts'
import * as auth from './auth.ts'
import { attachSnapshot, loadOfflineSnapshot } from './snapshot.ts'
import { ensureCopy } from './password.ts'
import { autoLockMinutes } from './settings.ts'
import { enrollPasskeyFlow, unlockPasskeyFlow } from './passkey-flow.ts'
import { askSoon, loadPlan } from './plan.ts'
import type { LockInfo, SessionLike } from './types.ts'
import { BROWSER_CLOSE_MIN, Locked } from './types.ts'

/** The server deleted the PIN on the 3rd wrong try (410). `pin` + `session` are already wiped: sign in in full. */
export class PinGone extends Error { constructor() { super('pin_gone') } }
/** A wrong PIN; `attemptsLeft` of 3 remain. */
export class PinWrong extends Error { constructor(public attemptsLeft: number) { super('pin_wrong') } }
/** The server refused the stored session (401): password + 2FA again; `sealed` stays, so no phrase. */
export class SessionEnded extends Error { constructor() { super('session_ended') } }
export { PasskeyUnavailable } from './passkey-flow.ts'

/** The locked session that survives failed tries (core's back-off counter lives in it); dropped on lock, sign-out, success. */
const held = new WeakMap<PassCore, SessionLike>()

/** A PIN try is wrong (401 with attempts_left), gone (410, or the server's own words) or something else. */
export function classifyPinError(e: unknown): PinGone | PinWrong | undefined {
  const m = e instanceof Error ? e.message : String(e)
  if (/pin_gone|exhausted|\bhttp 410\b/i.test(m)) return new PinGone()
  const left = /attempts_left\D{0,4}(\d+)/i.exec(m)
  if (left) return new PinWrong(Number(left[1]))
  if (/pin_wrong/i.test(m)) return new PinWrong(0)
  return undefined
}
const endedError = (e: unknown): boolean => /session_ended|vault_closed|\bhttp 401\b/i.test(e instanceof Error ? e.message : String(e))

async function deviceId(core: PassCore): Promise<string> {
  const have = (await core.env.local.get(['device_id'])).device_id as string | undefined
  if (have) return have
  const id = crypto.randomUUID()
  await core.env.local.set({ device_id: id })
  return id
}
const sealedSession = async (core: PassCore): Promise<Uint8Array | undefined> =>
  (core.stored = (await core.env.local.get(['session'])).session as Uint8Array | undefined)
const need = <T>(f: T | undefined, name: string): T => { if (!f) throw new Error(`${name} unavailable`); return f }

/** Auto-lock: 0 (or less) = never while open, so nothing is scheduled and a pending alarm is cancelled. */
export function armAutoLock(core: PassCore, minutes: number = core.autoLock): void {
  core.env.scheduleLock(minutes) // the env reads 0 as never (web: no timer; extension: no lock alarm, keep-alive on)
}

/** Sessions a try to unlock runs on: `free` would lose them with the key inside, so `opened` empties them when the try ends. */
const opening = new WeakSet<SessionLike>()
/** Runs one try to unlock on the locked session. A lock or a sign-out since `at` (`core.drops`) wins: the session is emptied and
 *  nothing is written, whatever came out of the try. */
export async function opened(core: PassCore, at: number, s: SessionLike, open: () => Promise<unknown>): Promise<void> {
  opening.add(s)
  try { if (core.drops === at) await open() } catch (e) { if (core.drops === at) throw e } finally { opening.delete(s) }
  if (core.drops === at) return
  if (held.get(core) === s) held.delete(core)
  try { s.signOut() } catch { /* already gone */ }
  try { s.free?.() } catch { /* already gone */ }
  throw new Locked()
}
function release(core: PassCore) {
  const s = held.get(core)
  held.delete(core)
  if (s && opening.has(s)) return
  try { s?.free?.() } catch { /* a try to unlock still runs on it: it goes when that ends, the lock goes on */ }
}
export async function lockedSession(core: PassCore): Promise<SessionLike> {
  let s = held.get(core)
  if (!s) { s = await core.env.makeSession(core.driver); held.set(core, s) }
  return s
}
const reasons = new WeakMap<PassCore, 'travel' | 'reload'>()
const unlockedOnce = new WeakSet<PassCore>()
/** Set just before `lock(core)` when something other than the user locks (travel mode on). Cleared on the next unlock. */
export function setLockReason(core: PassCore, r: 'travel' | 'reload'): void { reasons.set(core, r) }
export async function adopt(core: PassCore, s: SessionLike) {
  reasons.delete(core); unlockedOnce.add(core)
  held.delete(core)
  core.cutWrite = core.cutExport = core.cutImport = false // said on the lock screen that was just opened
  if (core.session && core.session !== s) { core.session.free?.() }
  core.session = core.watch(s)
  await core.loadAutoLock()
  armAutoLock(core)
  attachSnapshot(core)
  await loadPlan(core, await core.email())
  await loadOfflineSnapshot(core) // no network or offline: the stored snapshot makes the list readable (read-only)
  askSoon(core)
}
/** A session a device link opened (the wasm session is already the core's, so no `adopt`): the one wasm queue (a resume export or a
 *  list racing the registration threw "recursive use of an object"), the unlock-time setting and the lock timer. */
export async function adoptLinked(core: PassCore): Promise<void> {
  reasons.delete(core); unlockedOnce.add(core)
  await core.loadAutoLock()
  armAutoLock(core)
  attachSnapshot(core)
}
const same = (a: Uint8Array, b: Uint8Array): boolean => a.length === b.length && a.every((x, i) => x === b[i])
type Ended = { at: number; reason: string; lost?: boolean }
/** The sealed session was refused or its PIN is gone: forget it so the next unlock is a full sign-in. `revoked`: the server ended it, so the
 *  screen that follows says so (KV `ended`), until the vault opens again or the person signs out here. */
export async function endSession(core: PassCore, why: 'revoked' | 'pin' | 'unopened' = 'revoked') {
  release(core)
  // Another tab signed in since: that session is a new one and stays.
  const now = why === 'revoked' && core.stored ? (await core.env.local.get(['session'])).session as Uint8Array | undefined : undefined
  if (now && !same(now, core.stored!)) { if (core.importWaiting) core.cutImport = true; else if (core.lostWrite) core.cutWrite = true; return }
  await core.env.local.remove(why === 'pin' ? ['pin', 'session'] : ['session'])
  if (why !== 'revoked') return
  const was = (await core.env.local.get(['ended'])).ended as Ended | undefined
  if (!core.leaving) await core.env.local.set({ ended: { at: Date.now(), reason: 'revoked', lost: core.lostWrite || core.importWaiting || !!was?.lost } satisfies Ended })
}
/** A change that failed because the session had just ended: the lock screen says that it was not saved. */
export async function noteLost(core: PassCore): Promise<void> {
  const was = (await core.env.local.get(['ended'])).ended as Ended | undefined
  if (was && !was.lost && !core.session) await core.env.local.set({ ended: { ...was, lost: true } })
}

/** Registers the device if needed and writes the opaque `session` blob (token under a key from the master key) so a reload
 *  can resume. Call after every unlock. Returns the cause when it failed (also in `core.deviceError`). */
export async function persistSession(core: PassCore): Promise<string | undefined> {
  const s = core.session
  if (!s || !s.isUnlocked()) return undefined
  return auth.registerDevice(core)
}

const b64 = (b: Uint8Array): string => { let s = ''; for (const c of b) s += String.fromCharCode(c); return btoa(s) }
const unb64 = (s: string): Uint8Array => Uint8Array.from(atob(s), (c) => c.charCodeAt(0))

/** What the host keeps to resume the unlocked session later (base64): `r` the secret, `mem` a blob for memory-only storage,
 *  `disk` a blob that also needs the server's share (absent when the server has no such route: browser restart then locks). */
export type ResumeExport = { r: string; mem: string; disk?: string; local?: string }

/** Session resume (44): seals the unlocked session under a fresh random secret. The key rule is core's (exportResume). */
export async function exportResume(core: PassCore): Promise<ResumeExport | undefined> {
  const s = core.session
  if (!s || !s.isUnlocked() || !s.exportResume) return undefined
  const r = crypto.getRandomValues(new Uint8Array(32))
  const dev = await deviceId(core)
  // The server keeps the share only as long as the user's "stay unlocked" time (81), so a copied profile stops opening when it ends.
  const minutes = Math.max(1, Math.ceil(await autoLockMinutes(core)))
  const mem = await s.exportResume(r, dev, false, minutes)
  let disk: Uint8Array | undefined
  // Browser closes keeps no disk record, so no share is parked for one either.
  try { if (minutes < BROWSER_CLOSE_MIN) disk = await s.exportResume(r, dev, true, minutes) } catch { /* no server share: memory-only record */ }
  // The disk record keeps `local` (one-way from r) with its blob, never r: the blob opens only with local AND the server's share.
  const local = disk && s.resumeLocalPart ? s.resumeLocalPart(r) : undefined
  return { r: b64(r), mem: b64(mem), disk: disk && local ? b64(disk) : undefined, local: local && b64(local) }
}

/** Best effort, while still unlocked (call before the lock drops the session): the server forgets the share. */
export async function resumeRemoveShare(core: PassCore): Promise<void> {
  const s = core.session
  if (!s || !s.isUnlocked() || !s.resumeRemove) return
  try { await s.resumeRemove(await deviceId(core)) } catch { /* a server without the route, or offline: the record is wiped anyway */ }
}

/** Unlocks from a resume record. 'gone': it can never work (the server dropped the share, the session ended, a changed blob),
 *  drop it. 'retry': it may work later (offline). */
export async function resumeSession(core: PassCore, rec: { r: string; blob: string }): Promise<'ok' | 'gone' | 'retry'> {
  const at = core.drops
  const ss = await sealedSession(core)
  // `sealed` is not required: a device signed in from a QR (65) never had a password to seal under, only the sealed session.
  if (!ss) return 'gone'
  const s = await lockedSession(core)
  try {
    await opened(core, at, s, async () => need(s.resume?.bind(s), 'resume')(unb64(rec.blob), unb64(rec.r), ss, await deviceId(core)))
  } catch (e) {
    if (e instanceof Locked) return 'gone'
    const m = e instanceof Error ? e.message : String(e)
    if (endedError(e)) { await endSession(core); return 'gone' }
    release(core)
    return /resume_gone|decrypt|format|unavailable/i.test(m) ? 'gone' : 'retry'
  }
  await adopt(core, s)
  return 'ok'
}

/** Lock keeps `sealed` and the stored `session` blob and drops the wasm session object: keys, token and cache are gone. */
export async function lock(core: PassCore): Promise<void> {
  try { await auth.within(2000, persistSession(core)) } catch { /* a dead session, or no answer in time, just means a full sign-in next */ }
  dropWithoutPersist(core)
}

/** Drops the in-memory session and writes nothing to KV. For a sign-out seen from another tab: that tab already wiped
 *  the KV, and persisting here would put the session, device_id and revoke secret back. */
export function dropWithoutPersist(core: PassCore): void {
  release(core)
  core.dropSession()
}

const probed = new WeakMap<SessionLike, boolean>()
/** Passkey unlock exists in this wasm build? The stubs answer `not_implemented` whatever the state, so ask one, on the LIVE
 *  session only: wasm keeps ONE "session ended" flag, owned by the newest session made, so any extra session made just to probe
 *  (even the held locked one, early) can take it and a revoked session is then never seen. Locked: a stored passkey proves the
 *  enrol worked, so it exists; no stored passkey means no offer to show there anyway. */
export async function passkeyAvailable(core: PassCore, enrolled = false): Promise<boolean> {
  const s = core.session
  if (!s || !s.isUnlocked()) return enrolled
  const hit = probed.get(s)
  if (hit !== undefined) return hit
  let ok = !!(s.passkeyEnrollOptions && s.passkeyUnlock) // no env.webauthn: the extension worker has none, the page checks PublicKeyCredential
  if (ok) try { await s.passkeyEnrollOptions!() } catch (e) { ok = !/not_implemented/i.test(e instanceof Error ? e.message : String(e)) }
  probed.set(s, ok)
  return ok
}

export async function lockInfo(core: PassCore): Promise<LockInfo> {
  const kv = await core.env.local.get(['pin', 'passkey', 'session', 'sealed', 'ended'])
  const hadSession = !!(kv as any)?.session || !!(kv as any)?.sealed
  const s = held.get(core) ?? core.session
  const ended = core.session?.isUnlocked() ? undefined : kv.ended as Ended | undefined
  const st = s?.attemptState?.() ?? { failures: 0, waitUntilMs: 0 }
  return {
    pin: !!kv.pin, passkey: !!kv.passkey, passkeyAvailable: await passkeyAvailable(core, !!kv.passkey), attempts: st.failures, waitUntilMs: st.waitUntilMs,
    sessionEnded: !!kv.sealed && !kv.session && !(core.session?.isUnlocked()),
    lockReason: reasons.get(core) ?? (unlockedOnce.has(core) || core.droppedUnlocked || !hadSession ? undefined : 'reload'),
    lost: !!ended?.lost, ended: ended?.reason === 'revoked', cut: core.cutWrite && !core.session?.isUnlocked(),
    cutExport: core.cutExport && !core.session?.isUnlocked(),
    cutImport: core.cutImport && !core.session?.isUnlocked(),
  }
}

/** Password unlock: the password opens `sealed`, the stored session resumes. A wrong password keeps the locked session
 *  (core's back-off). Without a stored session (ended, or first run) it is a full sign-in. */
export async function unlock(core: PassCore, password: string): Promise<'signed_in' | 'second_factor'> {
  const at = core.drops
  const sealed = await core.sealedBytes()
  const ss = await sealedSession(core)
  if (!sealed || !ss || !(await core.email())) {
    if (core.drops !== at) throw new Locked()
    const out = await auth.unlock(core, password)
    reasons.delete(core); unlockedOnce.add(core)
    attachSnapshot(core)
    return out
  }
  const s = await lockedSession(core)
  try {
    await opened(core, at, s, async () => need(s.unlockPassword?.bind(s), 'unlockPassword')(sealed, password, ss, await deviceId(core)))
  } catch (e) {
    if (e instanceof Locked) throw e
    if (endedError(e)) { await endSession(core); throw new SessionEnded() }
    if (!/rate_limited|local_check_off/i.test(e instanceof Error ? e.message : String(e))) {
      const out = await staleCheck(core, password)
      if (out) return out
    }
    throw e
  }
  await adopt(core, s)
  await persistSession(core)
  ensureCopy(core, password) // a password unlock: the server's copy, in the background
  return 'signed_in'
}

/** The sealed key did not open with this password. Ask the server: if it accepts the password, the password was changed
 *  elsewhere and `sealed` is stale. The full sign-in then drops `sealed` (stale flag set), and the stored session and PIN
 *  (both made under the old key) go too, so the app shows the phrase set-up. A server refusal is a plain typo: undefined. */
async function staleCheck(core: PassCore, password: string): Promise<'signed_in' | 'second_factor' | undefined> {
  release(core)
  let out: 'signed_in' | 'second_factor'
  try { out = await auth.unlock(core, password) } catch (e) { if (e instanceof Locked) throw e; return undefined }
  reasons.delete(core); unlockedOnce.add(core)
  if (!(await core.sealedBytes())) await core.env.local.remove(['session', 'pin'])
  return out
}
export const unlockPassword = unlock

export async function setPin(core: PassCore, pin: string): Promise<void> {
  if (!(await need(core.env.tools, 'tools').pinValid(pin))) throw new Error('pin_invalid')
  const s = core.s()
  const rec = await need(s.pinSet?.bind(s), 'pinSet')(pin, await deviceId(core))
  await core.env.local.set({ pin: rec })
}

export async function removePin(core: PassCore): Promise<void> {
  const s = core.session
  if (s?.isUnlocked() && s.pinRemove) await s.pinRemove(await deviceId(core))
  await core.env.local.remove(['pin'])
}

export async function unlockWithPin(core: PassCore, pin: string): Promise<void> {
  const at = core.drops
  const rec = (await core.env.local.get(['pin'])).pin
  const ss = await sealedSession(core)
  if (!rec) throw new Error('pin_not_set')
  if (!ss) throw new SessionEnded()
  const s = await lockedSession(core)
  try {
    await opened(core, at, s, async () => need(s.pinUnlock?.bind(s), 'pinUnlock')(rec, pin, await deviceId(core), ss))
  } catch (e) {
    if (e instanceof Locked) throw e
    const c = classifyPinError(e)
    if (c instanceof PinGone) { await endSession(core, 'pin'); throw c } // wipe pin + session; sealed stays
    if (c) throw c
    if (endedError(e)) { await endSession(core); throw new SessionEnded() }
    throw e
  }
  await adopt(core, s)
  await persistSession(core)
}

type Stored = { record: unknown; credentialId: string }

export async function passkeyEnrollBegin(core: PassCore): Promise<string> {
  return need(core.s().passkeyEnrollOptions?.bind(core.s()), 'passkeyEnrollOptions')()
}
export async function passkeyEnrollFinish(core: PassCore, credentialId: string, prf: Uint8Array): Promise<void> {
  const s = core.s()
  const record = need(s.passkeySeal?.bind(s), 'passkeySeal')(prf, credentialId)
  await core.env.local.set({ passkey: { record, credentialId } satisfies Stored })
}
export async function enrollPasskey(core: PassCore): Promise<void> {
  const api = { passkeyEnrollBegin: () => passkeyEnrollBegin(core), passkeyEnrollFinish: (i: string, p: Uint8Array) => passkeyEnrollFinish(core, i, p), passkeyUnlockBegin: (i?: string) => passkeyUnlockBegin(core, i), passkeyUnlockFinish: (p: Uint8Array) => passkeyUnlockFinish(core, p) }
  await enrollPasskeyFlow(api, need(core.env.webauthn, 'webauthn'))
}

export async function removePasskey(core: PassCore): Promise<void> {
  await core.env.local.remove(['passkey'])
}

export async function passkeyUnlockBegin(core: PassCore, credentialId?: string): Promise<string> {
  let id = credentialId
  if (!id) {
    id = ((await core.env.local.get(['passkey'])).passkey as Stored | undefined)?.credentialId
    if (!id) throw new Error('passkey_not_set')
  }
  const s = core.session ?? (await lockedSession(core))
  return need(s.passkeyUnlockOptions?.bind(s), 'passkeyUnlockOptions')(id)
}
export async function passkeyUnlockFinish(core: PassCore, prf: Uint8Array): Promise<void> {
  const at = core.drops
  const stored = (await core.env.local.get(['passkey'])).passkey as Stored | undefined
  const ss = await sealedSession(core)
  if (!stored) throw new Error('passkey_not_set')
  if (!ss) throw new SessionEnded()
  const s = await lockedSession(core)
  try {
    await opened(core, at, s, async () => need(s.passkeyUnlock?.bind(s), 'passkeyUnlock')(stored.record, prf, ss, await deviceId(core)))
  } catch (e) {
    if (endedError(e)) { await endSession(core); throw new SessionEnded() }
    throw e
  }
  await adopt(core, s)
  await persistSession(core)
}
export async function unlockWithPasskey(core: PassCore): Promise<void> {
  const stored = (await core.env.local.get(['passkey'])).passkey as Stored | undefined
  if (!stored) throw new Error('passkey_not_set')
  if (!(await sealedSession(core))) throw new SessionEnded()
  const api = { passkeyEnrollBegin: () => passkeyEnrollBegin(core), passkeyEnrollFinish: (i: string, p: Uint8Array) => passkeyEnrollFinish(core, i, p), passkeyUnlockBegin: (i?: string) => passkeyUnlockBegin(core, i), passkeyUnlockFinish: (p: Uint8Array) => passkeyUnlockFinish(core, p) }
  await unlockPasskeyFlow(api, need(core.env.webauthn, 'webauthn'))
}

export async function online(core: PassCore): Promise<boolean> {
  const s = core.session ?? held.get(core)
  return s?.isOnline ? s.isOnline() : (typeof navigator === 'undefined' ? true : navigator.onLine !== false)
}

export async function lastSynced(core: PassCore): Promise<number> {
  return core.session?.lastSynced?.() ?? 0
}
