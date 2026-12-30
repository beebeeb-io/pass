// Vault and item sharing. Every key and crypto step is in wasm (share_flow); this file maps its snake_case shapes.
import type { PassCore } from './core.ts'
import { Locked } from './types.ts'
import type { Compare, Invite, Member, OutgoingShare, PeerError, Role, Safety, SessionLike, SharedItem } from './types.ts'
import { forgetVaults, serialise } from './items.ts'
import { withReads } from './plan.ts'
import { onQueue } from './snapshot.ts'
import { mayWrite, planRefusalIn } from './plan-state.ts'

interface WasmShare {
  members(vaultId: string): Promise<{ user_id: string; email?: string; role: Role }[]>
  invite(vaultId: string, email: string, role: string): Promise<void>
  invites(): Promise<{ id: string; vault_id: string; vault_name?: string | null; role: Role; inviter_email?: string; inviter_id?: string; accepted_here?: boolean; inviter_compared?: boolean; created_at?: string; status: string }[]>
  vaultInvites(vaultId: string): Promise<{ id: string; vault_id: string; role: Role; status: string; invitee_id?: string }[]>
  acceptInvite(id: string): Promise<void>
  declineInvite(id: string): Promise<void>
  ownUserId(): Promise<string>
  lookupEmail(email: string): string | null | undefined
  approveInvite(vaultId: string, inviteId: string, email: string, compared: boolean, keyFp: string): Promise<void>
  finishInvite(inviteId: string): Promise<void>
  safety(userId: string): Promise<Safety>
  peerRepin(email: string, userId: string, compared: boolean, keyFp: string): Promise<void>
  peersLoad(blob: string): void
  peersBlob(): string
  peersDirty(): boolean
  peersSaved(): void
  peersClear(): void
  peerMarkCompared(userId: string, keyFp: string): boolean
  peersList(): { email: string; user_id: string; key_fp: string; compared: boolean }[]
  setRole(vaultId: string, userId: string, role: string): Promise<void>
  removeMember(vaultId: string, userId: string): Promise<WasmOutgoing[]>
  myItemShares(): Promise<WasmOutgoing[]>
  revokeItemShare(shareId: string): Promise<void>
  transferOwnership(vaultId: string, userId: string): Promise<void>
  leaveVault(vaultId: string): Promise<void>
  shareItem(vaultId: string, itemId: string, email: string, role: string, compared: boolean, keyFp: string): Promise<void>
  pushItemShares(vaultId: string, itemId: string): Promise<number>
  sharedItems(): Promise<{ share_id: string; vault_id: string; item_id: string; role: Role; from_email?: string; from_id?: string; from_compared?: boolean; created_at?: number }[]>
  openSharedItem(shareId: string): Promise<{ id: string; item: SharedItem['item'] }>
}
interface WasmOutgoing { share_id: string; vault_id: string; item_id: string; role: Role; status: string; recipient_id: string; recipient_email?: string; recipient_compared?: boolean; shared_by?: string }
const outgoing = (x: WasmOutgoing): OutgoingShare => ({ shareId: x.share_id, vaultId: x.vault_id, itemId: x.item_id, role: x.role, status: x.status, recipientId: x.recipient_id, recipientEmail: x.recipient_email ?? '', recipientCompared: !!x.recipient_compared, ...(x.shared_by ? { sharedBy: x.shared_by } : {}) })
/** `quiet`: a poll. Reads the session without `core.s()`, so it does not count as activity and the auto-lock still fires. */
export function sessionOf(core: PassCore, quiet = false): SessionLike {
  if (!quiet) return core.s()
  if (!core.session || !core.session.isUnlocked()) throw new Locked()
  return core.session
}
const w = (core: PassCore, quiet = false): WasmShare => sessionOf(core, quiet) as unknown as WasmShare

// The pin store (wasm) belongs to the session; its sealed blob is the KV key `peers`, a map by own user id, so account B on this
// device never overwrites account A's pins. It is loaded once per session before the first call that reads or writes it, and
// written back after every call that left it changed; `peersSaved` is called only after the write went through. Its calls are not
// async in wasm, so they take their turn on the session's queue (`onQueue`): beside a running call they would throw.
const loaded = new WeakSet<object>()
const owners = new WeakMap<object, string>()
const RECURSIVE = /recursive use of an object|unsafe aliasing/i
const isBusy = (e: unknown) => RECURSIVE.test(e instanceof Error ? e.message : String(e))
async function peersReady(core: PassCore, quiet = false): Promise<WasmShare> {
  const s = w(core, quiet)
  if (loaded.has(s)) return s
  const uid = await s.ownUserId() // a busy session throws here and the caller sees it
  if (!uid) throw new Error('No account id for the pin store.')
  await onQueue(s, async () => {
    if (loaded.has(s)) return // another call loaded it while this one waited: loading again would drop what that one pinned
    try {
      s.peersClear()
      const all = (await core.env.local.get(['peers'])).peers
      const blob = all && typeof all === 'object' ? (all as Record<string, unknown>)[uid] : undefined
      if (typeof blob === 'string' && blob) s.peersLoad(blob)
    } catch (e) {
      if (isBusy(e)) throw e // a busy session is not an empty store: saving later would erase the pins
      /* a damaged blob: pins start empty, so the next contact is a first contact again (asks for a compare) */
    }
    owners.set(s, uid)
    loaded.add(s)
  })
  return s
}
/** The pinned contacts, read in turn. */
export const peerPins = (s: Pick<WasmShare, 'peersList'>): Promise<{ email: string; user_id: string; compared?: boolean }[]> => onQueue(s, () => s.peersList())
const emailsById = async (s: WasmShare): Promise<Map<string, string>> => new Map((await peerPins(s)).map((p) => [p.user_id, p.email]))
async function peersSave(core: PassCore, s: WasmShare): Promise<void> {
  try {
    await onQueue(s, async () => {
      if (!s.peersDirty()) return
      const uid = owners.get(s)
      if (!uid) return
      const prev = (await core.env.local.get(['peers'])).peers
      const all = prev && typeof prev === 'object' ? { ...(prev as Record<string, unknown>) } : {}
      all[uid] = s.peersBlob()
      await core.env.local.set({ peers: all })
      s.peersSaved() // only now: a failed set leaves the store dirty and the next write retries
    })
  } catch { /* the next call tries again */ }
}
export async function withPeers<T>(core: PassCore, f: (s: WasmShare) => Promise<T>, quiet = false): Promise<T> {
  const s = await peersReady(core, quiet)
  try { return await f(s) } finally { await peersSave(core, s) }
}

// The user id a `peer_key_changed` carried, by address (share) or `grant:<id>` (emergency): the repin that follows pins THAT id,
// not the one pinned before.
const changed = new Map<string, string>()
export function noteChanged(key: string, e: unknown): void {
  const pe = peerError(e)
  if (pe?.code === 'peer_key_changed' && pe.userId) changed.set(key.toLowerCase(), pe.userId)
}
export const changedId = (key: string): string | undefined => changed.get(key.toLowerCase())

/** Parses the `<code>:<json>` errors of the key hand-over; undefined for any other error. */
export function peerError(e: unknown): PeerError | undefined {
  const m = /(compare_required|peer_key_changed|invite_not_accepted):(\{.*\})/s.exec(e instanceof Error ? e.message : String(e))
  if (!m) return undefined
  try {
    const j = JSON.parse(m[2])
    if (m[1] === 'compare_required') return { code: 'compare_required', digits: j.digits ?? '', keyFp: j.key_fp ?? '', userId: j.user_id || undefined }
    if (m[1] === 'peer_key_changed') return { code: 'peer_key_changed', oldDigits: j.old_digits ?? '', newDigits: j.new_digits ?? '', newKeyFp: j.new_key_fp ?? '', userId: j.user_id || undefined }
    return { code: 'invite_not_accepted' }
  } catch { return undefined }
}

/** A sender's address: the one the server field holds when it is an address, else the pin store's for the id; '' when unknown
 *  (the field holds the user id when nothing resolved it, and an id is never shown). */
const senderEmail = (field: string | undefined, id: string | undefined, pins: Map<string, string>): string =>
  field && field.includes('@') ? field : (id && pins.get(id)) || ''
const validEmail = (e: string) => /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(e)
const norm = (e: string) => e.trim().toLowerCase()

export async function members(core: PassCore, vaultId: string, quiet = false): Promise<Member[]> {
  const s = await peersReady(core, quiet)
  const pins = await emailsById(s)
  const matched = new Set((await peerPins(s)).filter((p) => p.compared).map((p) => p.user_id))
  const me = norm(await core.email())
  // The own id marks "You" for every role (the server gives no address, so a non-owner has no email match).
  const myId = await s.ownUserId().catch(() => '')
  return (await s.members(vaultId)).map((m) => {
    const email = m.email || pins.get(m.user_id) || ''
    return { userId: m.user_id, email, role: m.role, self: (!!myId && m.user_id === myId) || (!!me && norm(email) === me), compared: matched.has(m.user_id) }
  })
}

const INVITE_EMAILS = 'inviteEmails'
async function inviteEmails(core: PassCore): Promise<Record<string, string>> {
  try { return (await core.env.local.get([INVITE_EMAILS]))[INVITE_EMAILS] ?? {} } catch { return {} }
}

/** Invites by address. The server gives no address back, so the typed address is kept here (KV `inviteEmails`, by invite id). */
export async function invite(core: PassCore, vaultId: string, email: string, role: Role): Promise<void> {
  const e = norm(email)
  if (!validEmail(e)) throw new Error('Enter a valid email address.')
  const s = w(core)
  const before = new Set((await s.vaultInvites(vaultId).catch(() => [])).map((i) => i.id))
  await s.invite(vaultId, e, role)
  try {
    const added = (await s.vaultInvites(vaultId)).filter((i) => !before.has(i.id))
    if (added.length === 1) await core.env.local.set({ [INVITE_EMAILS]: { ...(await inviteEmails(core)), [added[0].id]: e } })
  } catch { /* the row then shows without an address */ }
}

/** My invites. An invite the owner has approved ("ready") is finished here: the vault key is opened and stored under my account. */
export async function invites(core: PassCore, quiet = false): Promise<Invite[]> {
  return withPeers(core, async (s) => {
    const list = await s.invites()
    const pins = await emailsById(s)
    const out: Invite[] = []
    for (const i of list) {
      const state = i.status
      // Only an invite this client accepted is finished (H1.5); a "ready" one it never accepted stays listed, unfinished.
      if (state === 'ready' && i.accepted_here !== false) {
        try { await s.finishInvite(i.id); continue } catch { /* stays "ready" and is tried again on the next load */ }
      }
      out.push({ id: i.id, vaultId: i.vault_id, vaultName: i.vault_name ?? undefined, email: senderEmail(i.inviter_email, i.inviter_id, pins), role: i.role, state,
        inviterId: i.inviter_id || undefined, compared: !!i.inviter_compared, acceptedHere: i.accepted_here, since: i.created_at ? Date.parse(i.created_at) || undefined : undefined })
    }
    return out
  }, quiet)
}

/** The open invites of one vault, for its owner or manager. `email` is the address typed for it on this device (empty elsewhere). */
export async function vaultInvites(core: PassCore, vaultId: string, quiet = false): Promise<Invite[]> {
  const typed = await inviteEmails(core)
  return (await w(core, quiet).vaultInvites(vaultId)).map((i) => ({ id: i.id, vaultId: i.vault_id, email: typed[i.id] ?? '', role: i.role, state: i.status, inviteeId: i.invitee_id }))
}

export async function acceptInvite(core: PassCore, id: string): Promise<void> { await withPeers(core, (s) => s.acceptInvite(id)) }
export async function declineInvite(core: PassCore, id: string): Promise<void> { await withPeers(core, (s) => s.declineInvite(id)) }
/** Whether this page already knows the address (a pinned contact), for the "Found" pill; the server offers no lookup. */
export async function knowsEmail(core: PassCore, email: string): Promise<boolean> {
  const s = await peersReady(core)
  try { return !!(await onQueue(s, () => s.lookupEmail(norm(email)))) } catch { return false }
}

/** The user id a `repin` means: given, or the one the pin store holds for the address. */
async function repinId(s: WasmShare, email: string, r: string | true): Promise<string> {
  if (r !== true) return r
  const fresh = changedId(email) // the id the changed-key error carried
  if (fresh) return fresh
  const id = (await peerPins(s)).find((p) => norm(p.email) === norm(email))?.user_id
  if (!id) throw new Error('No pinned key for this address.')
  return id
}

/** Owner seals the vault key to the invitee. First contact: throws `compare_required` (see `peerError`) until `cmp` carries the
 *  key fingerprint of the number the person compared. */
export async function approveInvite(core: PassCore, vaultId: string, inviteId: string, email = '', cmp?: Compare): Promise<void> {
  // The typed address is what the id-swap check compares the invitee's key owner against: fall back to the one kept for this invite.
  const typed = norm(email) || norm((await inviteEmails(core))[inviteId] ?? '')
  await withPeers(core, async (s) => {
    if (cmp?.repinUserId) await s.peerRepin(typed, await repinId(s, typed, cmp.repinUserId), true, cmp.keyFp)
    try { await s.approveInvite(vaultId, inviteId, typed, !!cmp, cmp?.keyFp ?? '') } catch (e) { noteChanged(typed, e); throw e }
  })
}
export async function fingerprint(core: PassCore, userId: string): Promise<Safety> { return w(core).safety(userId) }
export async function setRole(core: PassCore, vaultId: string, userId: string, role: Role): Promise<void> { await w(core).setRole(vaultId, userId, role) }
/** Removes the member; returns the item shares I made to them in this vault so the caller can offer to revoke them. Empty also when
 *  that list could not be read: `myItemShares` tells. */
export async function removeMember(core: PassCore, vaultId: string, userId: string): Promise<OutgoingShare[]> {
  const s = await peersReady(core)
  try { return ((await s.removeMember(vaultId, userId)) ?? []).map(outgoing) } catch (e) {
    // 404: an earlier try worked and its answer was lost, or travel mode hides the vault. Only the list of people tells those apart.
    if (!/^\s*http 404\b/i.test((e as Error)?.message ?? '')) throw e
    const now = await s.members(vaultId).catch(() => undefined)
    if (!now || now.some((m) => m.user_id === userId)) throw e
    return []
  }
}
/** Every item share I may see: mine and those a manager shared from a vault I own (with `sharedBy`). */
export async function myItemShares(core: PassCore, quiet = false): Promise<OutgoingShare[]> { return ((await (await peersReady(core, quiet)).myItemShares()) ?? []).map(outgoing) }
export async function revokeItemShare(core: PassCore, shareId: string): Promise<void> { await w(core).revokeItemShare(shareId) }
/** "The numbers match" for `userId`'s number (the one of `keyFp`): marks the pin compared and saves the pin store. */
export async function markCompared(core: PassCore, userId: string, keyFp: string): Promise<boolean> {
  return withPeers(core, async (s) => {
    if (await onQueue(s, () => s.peerMarkCompared(userId, keyFp))) return true
    // An item share's sender is never pinned (item shares open automatically): pin it by id now, as compared (core's `repin`
    // fetches the key again and refuses when its fingerprint is not the one compared).
    await s.peerRepin('', userId, true, keyFp)
    return true
  })
}
export async function transferOwnership(core: PassCore, vaultId: string, userId: string): Promise<void> { await w(core).transferOwnership(vaultId, userId) }
export async function leaveVault(core: PassCore, vaultId: string): Promise<void> {
  await w(core).leaveVault(vaultId)
  forgetVaults(core, vaultId)
  // In offline the list is allowed, so the vault that was left goes out of the session and out of the copy.
  if (core.plan?.state === 'offline') await withReads(core, () => serialise(core, () => core.session!.listVaults())).catch(() => undefined)
}

/** Shares one item. First contact: throws `compare_required` until `cmp` carries the key fingerprint of the number compared;
 *  a changed key throws `peer_key_changed` and seals nothing. `repinUserId` pins the new key first (after that compare). */
export async function shareItem(core: PassCore, vaultId: string, itemId: string, email: string, role: Role, cmp?: Compare): Promise<void> {
  if (role === 'owner' || role === 'manager') throw new Error('An item can be shared as viewer or editor.')
  const e = norm(email)
  if (!validEmail(e)) throw new Error('Enter a valid email address.')
  await withPeers(core, async (s) => {
    if (cmp?.repinUserId) await s.peerRepin(e, await repinId(s, e, cmp.repinUserId), true, cmp.keyFp)
    try { await s.shareItem(vaultId, itemId, e, role, !!cmp, cmp?.keyFp ?? '') } catch (x) { noteChanged(e, x); throw x }
  })
}

/** After the owner saved an item: refreshes the copy of each share of it so recipients see the edit. Runs through the session
 *  call queue (attachSnapshot wraps it). Best effort: the save already succeeded, so this NEVER throws (a throw would make the
 *  UI show an error for a save that went through and re-run it). A failure comes back as a "shares not updated" warning for
 *  the caller; `missedShares` tells the page once, and `pushAgain` tries again. Whether the item has shares is only known inside wasm. */
type Behind = { vaultId: string; itemId: string; at: number }
const PUSH_AGAIN_MS = 60_000
/** Items whose shared copies are behind, and whether the person still has to hear it. */
const behind = new WeakMap<PassCore, { items: Map<string, Behind>; tell: boolean }>()
export function noteBehind(core: PassCore, vaultId: string, itemId: string, failed?: unknown): void {
  const b = behind.get(core) ?? { items: new Map<string, Behind>(), tell: false }
  behind.set(core, b)
  if (failed === undefined || planRefusalIn(failed instanceof Error ? failed.message : String(failed))) return void b.items.delete(itemId)
  b.items.set(itemId, { vaultId, itemId, at: Date.now() })
  b.tell = true
}
/** Read once, then false. */
export async function missedShares(core: PassCore): Promise<boolean> {
  const b = behind.get(core)
  const tell = !!b?.tell
  if (b) b.tell = false
  return tell
}
/** With a read of the vault: what is behind goes again, after the answer and at most once a minute. No activity of the person. */
export function pushAgain(core: PassCore, vaultId: string): void {
  const s = core.session as unknown as Partial<WasmShare> | undefined
  if (!s?.pushItemShares || !mayWrite(core.plan)) return
  for (const x of behind.get(core)?.items.values() ?? []) {
    if (x.vaultId !== vaultId || Date.now() - x.at < PUSH_AGAIN_MS) continue
    x.at = Date.now()
    void s.pushItemShares(x.vaultId, x.itemId).then(() => noteBehind(core, x.vaultId, x.itemId), () => undefined)
  }
}

/** `quiet`: after an import, by itself, so no activity of the person. */
export async function pushItemShares(core: PassCore, vaultId: string, itemId: string, quiet = false): Promise<string | undefined> {
  const s = sessionOf(core, quiet) as unknown as Partial<WasmShare>
  if (!s.pushItemShares) return undefined
  try { await s.pushItemShares(vaultId, itemId); noteBehind(core, vaultId, itemId); return undefined } catch (e) {
    noteBehind(core, vaultId, itemId, e)
    return `Saved, but the shared copies were not updated: ${e instanceof Error ? e.message : String(e)}`
  }
}

/** Items other people shared with me, opened (each with its own item key). One that fails to open is listed without its body.
 *  `quiet`: the page asked by itself, so it does not count as activity. */
export async function sharedItems(core: PassCore, quiet = false): Promise<SharedItem[]> {
  if (core.plan?.state === 'offline' && core.reading === 0) throw new Error('http 403: {"error":"pass_sync_stopped"}')
  const s = await peersReady(core, quiet)
  const pins = await emailsById(s)
  const list = await s.sharedItems()
  return Promise.all(list.map(async (x) => {
    let item: SharedItem['item']
    try { item = (await s.openSharedItem(x.share_id)).item } catch { /* listed without a body */ }
    return { vaultId: x.vault_id, itemId: x.item_id, role: x.role, from: senderEmail(x.from_email, x.from_id, pins) || undefined, fromId: x.from_id || undefined, compared: !!x.from_compared, shareId: x.share_id, item, since: x.created_at ? x.created_at * 1000 : undefined }
  }))
}
