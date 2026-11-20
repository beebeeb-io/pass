// Vault and item sharing. Every key and crypto step is in wasm (share_flow); this file maps its snake_case shapes.
import type { PassCore } from './core.ts'
import type { Invite, Member, Role, SharedItem } from './types.ts'

interface WasmShare {
  members(vaultId: string): Promise<{ user_id: string; email?: string; role: Role }[]>
  invite(vaultId: string, email: string, role: string): Promise<void>
  invites(): Promise<{ id: string; vault_id: string; vault_name?: string | null; role: Role; inviter_email?: string; status: string }[]>
  vaultInvites(vaultId: string): Promise<{ id: string; vault_id: string; role: Role; status: string }[]>
  acceptInvite(id: string): Promise<void>
  approveInvite(vaultId: string, inviteId: string): Promise<void>
  finishInvite(inviteId: string): Promise<void>
  fingerprint(userId: string): Promise<string>
  setRole(vaultId: string, userId: string, role: string): Promise<void>
  removeMember(vaultId: string, userId: string): Promise<void>
  transferOwnership(vaultId: string, userId: string): Promise<void>
  leaveVault(vaultId: string): Promise<void>
  shareItem(vaultId: string, itemId: string, email: string, role: string): Promise<void>
  pushItemShares(vaultId: string, itemId: string): Promise<number>
  sharedItems(): Promise<{ share_id: string; vault_id: string; item_id: string; role: Role; from_email?: string }[]>
  openSharedItem(shareId: string): Promise<{ id: string; item: SharedItem['item'] }>
}
const w = (core: PassCore) => core.s() as unknown as WasmShare

export async function members(core: PassCore, vaultId: string): Promise<Member[]> {
  return (await w(core).members(vaultId)).map((m) => ({ userId: m.user_id, email: m.email ?? '', role: m.role }))
}

export async function invite(core: PassCore, vaultId: string, email: string, role: Role): Promise<void> {
  const e = email.trim().toLowerCase()
  if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(e)) throw new Error('Enter a valid Beebeeb address.')
  await w(core).invite(vaultId, e, role)
}

/** My invites. An invite the owner has approved ("ready") is finished here: the vault key is opened and stored under my account. */
export async function invites(core: PassCore): Promise<Invite[]> {
  const s = w(core)
  const list = await s.invites()
  const out: Invite[] = []
  for (const i of list) {
    const state = i.status
    if (state === 'ready') {
      try { await s.finishInvite(i.id); continue } catch { /* stays "ready" and is tried again on the next load */ }
    }
    out.push({ id: i.id, vaultId: i.vault_id, vaultName: i.vault_name ?? undefined, email: i.inviter_email ?? '', role: i.role, state })
  }
  return out
}

/** The open invites of one vault, for its owner or manager. The server gives no address back: `email` is empty. */
export async function vaultInvites(core: PassCore, vaultId: string): Promise<Invite[]> {
  return (await w(core).vaultInvites(vaultId)).map((i) => ({ id: i.id, vaultId: i.vault_id, email: '', role: i.role, state: i.status }))
}

export async function acceptInvite(core: PassCore, id: string): Promise<void> { await w(core).acceptInvite(id) }
export async function approveInvite(core: PassCore, vaultId: string, inviteId: string): Promise<void> { await w(core).approveInvite(vaultId, inviteId) }
export async function fingerprint(core: PassCore, userId: string): Promise<string> { return w(core).fingerprint(userId) }
export async function setRole(core: PassCore, vaultId: string, userId: string, role: Role): Promise<void> { await w(core).setRole(vaultId, userId, role) }
export async function removeMember(core: PassCore, vaultId: string, userId: string): Promise<void> { await w(core).removeMember(vaultId, userId) }
export async function transferOwnership(core: PassCore, vaultId: string, userId: string): Promise<void> { await w(core).transferOwnership(vaultId, userId) }
export async function leaveVault(core: PassCore, vaultId: string): Promise<void> { await w(core).leaveVault(vaultId) }

export async function shareItem(core: PassCore, vaultId: string, itemId: string, email: string, role: Role): Promise<void> {
  if (role === 'owner' || role === 'manager') throw new Error('An item can be shared as viewer or editor.')
  await w(core).shareItem(vaultId, itemId, email.trim().toLowerCase(), role)
}

/** After the owner saved an item: refreshes the copy of each share of it so recipients see the edit. Runs through the session
 *  call queue (attachSnapshot wraps it). Best effort: the save already succeeded, so this NEVER throws (a throw would make the
 *  UI show an error for a save that went through and re-run it). A failure comes back as a "shares not updated" warning for
 *  the caller to show as a notice; the next save pushes again. Whether the item has shares is only known inside wasm. */
export async function pushItemShares(core: PassCore, vaultId: string, itemId: string): Promise<string | undefined> {
  const s = core.s() as unknown as Partial<WasmShare>
  if (!s.pushItemShares) return undefined
  try { await s.pushItemShares(vaultId, itemId); return undefined } catch (e) {
    return `Saved, but the shared copies were not updated: ${e instanceof Error ? e.message : String(e)}`
  }
}

/** Items other people shared with me, opened (each with its own item key). One that fails to open is listed without its body. */
export async function sharedItems(core: PassCore): Promise<SharedItem[]> {
  const s = w(core)
  const list = await s.sharedItems()
  return Promise.all(list.map(async (x) => {
    let item: SharedItem['item']
    try { item = (await s.openSharedItem(x.share_id)).item } catch { /* listed without a body */ }
    return { vaultId: x.vault_id, itemId: x.item_id, role: x.role, from: x.from_email || undefined, item }
  }))
}
