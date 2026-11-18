// Emergency access. The grant, the seal and the open all happen in wasm (`emergency.rs`); this file maps the shapes.
import type { PassCore } from './core.ts'
import type { EmergencyGrant, Item, Vault } from './types.ts'

/** The wasm session methods the SessionLike type does not list. */
type Wasm = {
  emergencyList(): Promise<unknown>
  emergencyInvite(email: string, waitDays: number): Promise<void>
  emergencyAccept(id: string): Promise<void>
  emergencyConfirm(id: string): Promise<void>
  emergencyFingerprint(id: string): Promise<string>
  emergencyRequest(id: string): Promise<void>
  emergencyDecide(id: string, approve: boolean): Promise<void>
  emergencyOpen(id: string): Promise<unknown>
}
const w = (core: PassCore) => core.s() as unknown as Wasm

/** A vault opened through a released grant: read-only, the decrypted items ride along. */
export type EmergencyVault = Vault & { items: { id: string; item: Item }[] }

interface RawGrant { id: string; email: string; mine: boolean; wait_days: number; status: string; requested_at?: number | null }

export async function emergencyList(core: PassCore): Promise<EmergencyGrant[]> {
  const raw = (await w(core).emergencyList()) as RawGrant[]
  return raw.map((g) => ({
    id: g.id, email: g.email, waitDays: g.wait_days, state: g.status,
    direction: g.mine ? 'grantor' : 'grantee', requestedAt: g.requested_at ?? undefined,
  }))
}
export const emergencyInvite = async (core: PassCore, email: string, waitDays: number): Promise<void> => {
  const d = Math.round(waitDays)
  if (!(d >= 1 && d <= 30)) throw new Error('The wait is 1 to 30 days.')
  await w(core).emergencyInvite(email.trim(), d)
}
export const emergencyAccept = async (core: PassCore, id: string): Promise<void> => w(core).emergencyAccept(id)
/** The grantee's safety number for the confirm step. */
export const emergencyFingerprint = async (core: PassCore, id: string): Promise<string> => w(core).emergencyFingerprint(id)
/** Confirming wraps the vault key to the grantee: refused unless the grantor said the safety number matches. */
export const emergencyConfirm = async (core: PassCore, id: string, safetyMatches: boolean): Promise<void> => {
  if (safetyMatches !== true) throw new Error('Check the safety number with your contact first.')
  await w(core).emergencyConfirm(id)
}
export const emergencyRequest = async (core: PassCore, id: string): Promise<void> => w(core).emergencyRequest(id)
export const emergencyDecide = async (core: PassCore, id: string, approve: boolean): Promise<void> => w(core).emergencyDecide(id, approve)
export async function emergencyOpen(core: PassCore, id: string): Promise<Vault[]> {
  const raw = (await w(core).emergencyOpen(id)) as { vault_id: string; name: string; items: [string, Item][] }[]
  return raw.map((v): EmergencyVault => ({
    id: v.vault_id, role: 'viewer', revision: 0, name: v.name, icon: 'vault',
    items: v.items.map(([iid, item]) => ({ id: iid, item })),
  }))
}
