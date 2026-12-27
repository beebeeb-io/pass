// Step-up, account delete, sessions, devices, activity. Every call runs in the wasm session; wasm returns snake_case rows.
import type { PassCore } from './core.ts'
import type { ActivityPage, DeviceInfo, PassApi, SessionInfo } from './types.ts'

const need = <K extends 'stepUp' | 'deleteAccount' | 'sessions' | 'revokeSession' | 'revokeOthers' | 'devices' | 'activity'>(core: PassCore, k: K) => {
  const s = core.s()
  const f = s[k]
  if (!f) throw new Error('account calls unavailable')
  return (f as Function).bind(s) as NonNullable<typeof s[K]>
}

interface RawSession { id: string; device_name?: string; deviceName?: string; created_at?: number; createdAt?: number; last_seen_at?: number; lastSeen?: number; current?: boolean }
const row = (r: RawSession) => ({
  id: r.id,
  name: r.device_name ?? r.deviceName ?? '',
  createdAt: r.created_at ?? r.createdAt ?? 0,
  lastSeen: r.last_seen_at ?? r.lastSeen ?? 0,
  current: r.current === true,
})

export async function stepUp(core: PassCore, password: string): ReturnType<PassApi['stepUp']> {
  return need(core, 'stepUp')(password)
}
export async function deleteAccount(core: PassCore, confirmToken: string, code?: string, storeRenewalKnown?: boolean): ReturnType<PassApi['deleteAccount']> {
  await need(core, 'deleteAccount')(confirmToken, code, storeRenewalKnown)
}
export async function sessions(core: PassCore): ReturnType<PassApi['sessions']> {
  const rows = (await need(core, 'sessions')()) as unknown as RawSession[]
  return rows.map((r): SessionInfo => ({ id: r.id, deviceName: row(r).name, createdAt: row(r).createdAt, lastSeen: row(r).lastSeen, current: row(r).current }))
}
export async function revokeSession(core: PassCore, id: string): ReturnType<PassApi['revokeSession']> {
  await need(core, 'revokeSession')(id)
}
export async function revokeOthers(core: PassCore): ReturnType<PassApi['revokeOthers']> {
  await need(core, 'revokeOthers')()
}
export async function devices(core: PassCore): ReturnType<PassApi['devices']> {
  const rows = (await need(core, 'devices')()) as unknown as RawSession[]
  return rows.map((r): DeviceInfo => row(r))
}
interface RawActivity { id: string; kind: string; at: number; device_name?: string | null; ip_region?: string | null; detail?: string; ip?: string }
export async function activity(core: PassCore, cursor?: string): ReturnType<PassApi['activity']> {
  const p = (await need(core, 'activity')(cursor)) as unknown as { entries: RawActivity[]; next?: string | null }
  return {
    entries: p.entries.map((e) => {
      const detail = e.device_name ?? e.detail
      const ip = e.ip_region ?? e.ip
      return { id: e.id, kind: e.kind, at: e.at, ...(detail ? { detail } : {}), ...(ip ? { ip } : {}) }
    }),
    ...(p.next ? { next: p.next } : {}),
  } satisfies ActivityPage
}
