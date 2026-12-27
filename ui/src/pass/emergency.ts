// Emergency access. The grant, the seal and the open all happen in wasm (`emergency.rs`); this file maps the shapes.
import type { PassCore } from './core.ts'
import type { EmergencyGrant, Item, Safety, Vault } from './types.ts'
import { forgetVaults, wroteAll } from './items.ts'
import { changedId, noteChanged, peerPins, sessionOf, withPeers } from './share.ts'

/** The wasm session methods the SessionLike type does not list. */
type Wasm = {
  emergencyList(): Promise<unknown>
  emergencyInvite(email: string, waitDays: number): Promise<void>
  emergencyAccept(id: string): Promise<void>
  emergencyConfirm(id: string, compared: boolean, keyFp: string): Promise<boolean>
  emergencyCodes(id: string, allow: boolean): Promise<void>
  emergencyFingerprint(id: string): Promise<string>
  emergencySafety(id: string): Promise<Safety>
  peersList(): { email: string; user_id: string; key_fp: string; compared: boolean }[]
  peerRepin(email: string, userId: string, compared: boolean, keyFp: string): Promise<void>
  emergencyRequest(id: string): Promise<void>
  emergencyDecide(id: string, approve: boolean): Promise<void>
  emergencyRemove(id: string): Promise<void>
  emergencyOpen(id: string): Promise<unknown>
}
const w = (core: PassCore, quiet = false) => sessionOf(core, quiet) as unknown as Wasm

/** An item of an opened vault. `held`: it also has a one-time code the owner has not included. `account`: a login for Beebeeb itself, without its password, codes, notes and other fields. */
export interface EmergencyItem { id: string; item: Item; held?: boolean; account?: boolean }
/** A vault opened through a released grant: read-only, the decrypted items ride along. */
export type EmergencyVault = Vault & { items: EmergencyItem[] }

interface RawGrant {
  id: string; email: string; mine: boolean; wait_days: number; status: string; requested_at?: number | null
  wait_started_at?: number | null; release_at?: number | null; mail_pending?: boolean | null
  codes?: boolean | null; travel?: boolean | null
}
/** Times arrive in ms from the crate; a value that looks like unix seconds is converted. */
const ms = (t?: number | null): number | undefined => (t == null ? undefined : t < 1e11 ? t * 1000 : t)

// The typed address of an invite, by grant id: the server may not return it (unknown address), so the pending row keeps it.
const EMAILS = 'emergencyEmails'
async function typedEmails(core: PassCore): Promise<Record<string, string>> {
  try { return (await core.env.local.get([EMAILS]))[EMAILS] ?? {} } catch { return {} }
}

/** `quiet`: asked by the app itself, so it does not count as activity for the auto-lock. */
export async function emergencyList(core: PassCore, quiet = false): Promise<EmergencyGrant[]> {
  const raw = (await w(core, quiet).emergencyList()) as RawGrant[]
  const typed = await typedEmails(core)
  return raw.map((g) => ({
    id: g.id, email: g.email || (g.mine ? typed[g.id] : '') || '', waitDays: g.wait_days, state: g.status,
    direction: g.mine ? 'grantor' : 'grantee', requestedAt: ms(g.requested_at),
    waitStartedAt: ms(g.wait_started_at), releaseAt: ms(g.release_at), mailPending: !!g.mail_pending,
    codes: g.codes ?? undefined, travel: !!g.travel,
  }))
}
export const emergencyInvite = async (core: PassCore, email: string, waitDays: number): Promise<void> => {
  const d = Math.round(waitDays)
  if (!(d >= 1 && d <= 30)) throw new Error('The wait is 1 to 30 days.')
  const addr = email.trim().toLowerCase()
  if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(addr)) throw new Error('Enter a valid email address.')
  if (addr === (await core.email()).trim().toLowerCase()) throw new Error('That is your own address. Add someone you trust.')
  const before = new Set((await w(core).emergencyList().catch(() => []) as RawGrant[]).map((g) => g.id))
  await w(core).emergencyInvite(addr, d)
  try {
    const added = ((await w(core).emergencyList()) as RawGrant[]).filter((g) => g.mine && !before.has(g.id))
    if (added.length === 1) await core.env.local.set({ [EMAILS]: { ...(await typedEmails(core)), [added[0].id]: addr } })
  } catch { /* the row then shows without an address */ }
}
/** The grantee's accept pins the grantor's key: the pin store is loaded first and saved after. */
export const emergencyAccept = async (core: PassCore, id: string): Promise<void> => withPeers(core, async () => w(core).emergencyAccept(id))
/** The safety number of the grant (both sides see the same 60 digits) and the fingerprint of the key it was computed from. */
export const emergencySafety = async (core: PassCore, id: string): Promise<Safety> => withPeers(core, async () => (await w(core).emergencySafety(id)) as Safety)
export const emergencyFingerprint = async (core: PassCore, id: string): Promise<string> => (await emergencySafety(core, id)).digits
/** Confirming wraps the vault key to the grantee, to exactly the key of `keyFp`: refused unless the grantor said the number matches.
 *  `repinEmail`: after a "their key changed" warning and a new compare, pins the new key first.
 *  false: confirmed, but without one-time codes. It writes the vaults' data and can write the "Beebeeb Pass" entry, also when it fails halfway. */
export const emergencyConfirm = async (core: PassCore, id: string, compared: boolean, keyFp: string, repinEmail?: string): Promise<boolean> => {
  if (compared !== true || !keyFp) throw new Error('Check the safety number with your contact first.')
  return withPeers(core, async (s0) => {
    const s = s0 as unknown as Wasm
    if (repinEmail) {
      // The id the changed-key error carried, not the old pinned one.
      const uid = changedId(`grant:${id}`) ?? (await peerPins(s)).find((p) => p.email.toLowerCase() === repinEmail.toLowerCase())?.user_id
      if (!uid) throw new Error('No pinned key for this address.')
      await s.peerRepin(repinEmail.toLowerCase(), uid, true, keyFp)
    }
    try { return await s.emergencyConfirm(id, true, keyFp) } catch (e) { noteChanged(`grant:${id}`, e); throw e } finally { forgetVaults(core); wroteAll(core) }
  })
}
/** Includes the one-time codes for this contact or leaves them out. The vaults' own data changes, so their revisions move on. */
export const emergencyCodes = async (core: PassCore, id: string, allow: boolean): Promise<void> => {
  try { await w(core).emergencyCodes(id, allow) } finally { forgetVaults(core) }
}
export const emergencyRequest = async (core: PassCore, id: string): Promise<void> => w(core).emergencyRequest(id)
export const emergencyDecide = async (core: PassCore, id: string, approve: boolean): Promise<void> => w(core).emergencyDecide(id, approve)
/** Ends the grant, from either side. The server says 404 only when it is gone: ended by the other side, or by an earlier try whose answer was lost. */
export const emergencyRemove = async (core: PassCore, id: string): Promise<void> => {
  try { await w(core).emergencyRemove(id) } catch (e) { if (!/^\s*http 404\b/i.test((e as Error)?.message ?? '')) throw e }
}
export async function emergencyOpen(core: PassCore, id: string): Promise<Vault[]> {
  const raw = (await withPeers(core, async () => w(core).emergencyOpen(id))) as { vault_id: string; name: string; items: [string, Item][]; held?: string[]; account?: string[] }[]
  return raw.map((v): EmergencyVault => ({
    id: v.vault_id, role: 'viewer', revision: 0, name: v.name, icon: 'vault',
    // The same items as on the iPhone and the desktop: without what is in Trash, and without the account entry (Beebeeb Pass, the
    // crate's `bb_account` mark on a login), which is not a login to use for the owner.
    items: v.items.filter(([, item]) => !item.trashed && (item as { bb_account?: unknown }).bb_account !== true)
      .map(([iid, item]) => ({ id: iid, item, held: !!v.held?.includes(iid), account: !!v.account?.includes(iid) })),
  }))
}
