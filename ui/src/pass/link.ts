// Device link: a new browser asks (QR + code), a signed-in device approves. Every key step runs in wasm.
import { registerDevice } from './auth.ts'
import { ensureCopy } from './password.ts'
import { adoptLinked } from './lock.ts'
import type { PassCore } from './core.ts'
import type { LinkClaim, PassApi, SessionLike } from './types.ts'

const need = <K extends keyof SessionLike>(s: SessionLike, k: K): NonNullable<SessionLike[K]> => {
  const f = s[k]
  if (!f) throw new Error('device link unavailable')
  return (f as Function).bind(s) as NonNullable<SessionLike[K]>
}

/** The new browser has no account session yet: make a signed-out one to carry the link. */
async function linkSession(core: PassCore): Promise<SessionLike> {
  if (!core.session) core.session = core.watch(await core.env.makeSession(core.driver))
  return core.session
}

export async function linkStart(core: PassCore, deviceName: string): ReturnType<PassApi['linkStart']> {
  return need(await linkSession(core), 'linkStart')(deviceName)
}

export async function linkPoll(core: PassCore, linkId: string): ReturnType<PassApi['linkPoll']> {
  return need(await linkSession(core), 'linkPoll')(linkId)
}

/** Opens the approved link: wasm returns the master key sealed under the password; it is kept like the phrase-sealed key. */
export async function linkFinish(core: PassCore, linkId: string, password: string): Promise<string | undefined> {
  const s = await linkSession(core)
  const sealed = await need(s, 'linkFinish')(linkId, password)
  if (!s.isUnlocked()) s.unlockSealed(sealed, password)
  await adoptLinked(core)
  const em = (await core.email()).toLowerCase()
  await core.env.local.set({ sealed: { email: em, b64: btoa(String.fromCharCode(...sealed)) } })
  core.touch()
  // The link is already open: a registration failure stays in `core.deviceError` (a notice), it is not an error.
  const note = await registerDevice(core)
  ensureCopy(core, password)
  return note
}

export async function linkPending(core: PassCore): ReturnType<PassApi['linkPending']> {
  return need(core.s(), 'linkPending')()
}

export async function linkApprove(core: PassCore, linkId: string, code: string): Promise<void> {
  // The first call sends the approver's message; the new device answers within a poll or two (`link_waiting`).
  const approve = need(core.s(), 'linkApproveTyped')
  for (let i = 0; ; i++) {
    try { return await approve(linkId, code) } catch (e) {
      if (!/link_waiting/.test((e as Error).message ?? String(e)) || i >= 40) throw e
      await new Promise((r) => setTimeout(r, 1500))
    }
  }
}

/** Drops a link's state in wasm. Sync and best effort: nothing to drop without a session. */
export function linkCancel(core: PassCore, linkId: string): void {
  try { core.session?.linkCancel?.(linkId) } catch { /* nothing to drop */ }
}

export async function linkDeny(core: PassCore, linkId: string): Promise<void> {
  await need(core.s(), 'linkDeny')(linkId)
}

/** New browser, no sign-in: the relay starts an anonymous link (QR + pairing code); the approver's device does the rest. */
export async function linkStartAnon(core: PassCore, deviceName: string): ReturnType<PassApi['linkStartAnon']> {
  return need(await linkSession(core), 'linkStartAnon')(deviceName)
}

export async function linkShortCode(core: PassCore, linkId: string): Promise<string | undefined> {
  return core.session?.linkShortCode?.(linkId) ?? undefined
}

/** After approval: adopts the session the relay minted and opens the vault with the delivered key. No password: the key is
 *  sealed for this device under a random secret that is dropped here. A reload or a worker restart resumes under the unlock
 *  time (44, `resumeSession`: it needs the sealed session, not `sealed`); a lock keeps `session` + `email`, so the lock screen (PIN, passkey, password) shows. */
export async function linkFinishDevice(core: PassCore, linkId: string): Promise<string | undefined> {
  const s = await linkSession(core)
  const secret = crypto.getRandomValues(new Uint8Array(32))
  try { await need(s, 'linkFinishDevice')(linkId, secret) } finally { secret.fill(0) }
  await adoptLinked(core)
  // No password here, so no `sealed`: the account email (GET /auth/me) is what makes a later lock a lock, not a sign-out.
  // Needs the session's `accountEmail` (wasm, not in SessionLike yet); without it the email stays unknown.
  try {
    const em = (await (s as SessionLike & { accountEmail?(): Promise<string> }).accountEmail?.())?.trim()
    if (em) await core.env.local.set({ email: em })
  } catch { /* best effort: registerDevice below still reports its own failures */ }
  core.touch()
  return registerDevice(core)
}

/** Approver: a QR text (`beebeeb-link:…`) finds the link by its session id, anything else is read as the pairing code. */
export async function linkClaim(core: PassCore, scannedOrPairing: string, code: string): Promise<LinkClaim> {
  const v = scannedOrPairing.trim()
  return v.startsWith('beebeeb-link:') ? need(core.s(), 'linkClaimBySession')(v, code) : need(core.s(), 'linkClaimByCode')(v, code)
}

export async function linkAnonReview(core: PassCore, linkId: string, code: string): ReturnType<PassApi['linkAnonReview']> {
  return need(core.s(), 'linkAnonReview')(linkId, code)
}
