// Per-device settings in KV: auto-lock, never-offer list; get/set for the rest are task work.
import type { PassCore } from './core.ts'
import { armAutoLock } from './lock.ts'
import { DEFAULT_AUTOLOCK_MIN, IMMEDIATE_LOCK_MIN, normHost } from './types.ts'
import type { Autofill, SettingKey, Settings } from './types.ts'

/** Presets in minutes; 0 = never while this tab is open (no idle timer). types.ts' AUTOLOCK_CHOICES may lack 0, so it is allowed here. */
const LOCK_OK = [IMMEDIATE_LOCK_MIN, 1, 5, 15, 30, 60, 240, 0]
const lockMin = (m: unknown): number => (LOCK_OK.includes(Number(m)) && m !== null && m !== '' ? Number(m) : DEFAULT_AUTOLOCK_MIN)
export const CLIP_OK = [15, 30, 90, 0]
export const DEFAULT_CLIP_SECS = 90

/** KV key (pf-117, in the store's key list): epoch ms until which the "Unlock faster" offer stays hidden ("Not now" = now + 30 days). Not part of `Settings`: read it with a cast. */
export const OFFER_SNOOZE = 'offer_snooze'
export const OFFER_SNOOZE_MS = 30 * 24 * 3600 * 1000

export async function autoLockMinutes(core: PassCore): Promise<number> {
  const raw = (await core.env.local.get(['autoLockMin'])).autoLockMin
  core.autoLock = raw === undefined ? DEFAULT_AUTOLOCK_MIN : lockMin(raw)
  core.autoLockLoaded = true
  return core.autoLock
}
export async function setAutoLockMinutes(core: PassCore, m: number): Promise<number> {
  core.autoLock = lockMin(m)
  core.autoLockLoaded = true
  await core.env.local.set({ autoLockMin: core.autoLock })
  if (core.session?.isUnlocked()) { core.touch(); armAutoLock(core, core.autoLock) } // the new timeout counts from now; 0 cancels it
  return core.autoLock
}

export const AUTOFILL_DEFAULT: Autofill = { enabled: true, offerSave: true, never: [] }
export function normAutofill(raw: unknown): Autofill {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const never = Array.isArray(r.never) ? [...new Set(r.never.filter((x): x is string => typeof x === 'string').map(normHost).filter(Boolean))].sort() : []
  return { enabled: typeof r.enabled === 'boolean' ? r.enabled : true, offerSave: typeof r.offerSave === 'boolean' ? r.offerSave : true, never }
}

export async function neverOfferList(core: PassCore): Promise<string[]> {
  return (await core.env.local.get(['neverOffer'])).neverOffer ?? []
}
export async function setNeverOffer(core: PassCore, host: string, on: boolean): Promise<string[]> {
  const h = normHost(host)
  if (!h) return neverOfferList(core)
  const cur = (await neverOfferList(core)).filter((x) => normHost(x) !== h)
  const next = on ? [...cur, h].sort() : cur
  const af = normAutofill((await core.env.local.get(['autofill'])).autofill)
  await core.env.local.set({ neverOffer: next, autofill: { ...af, never: next } }) // mirror into `autofill.never` for the extension
  return next
}

export async function getSetting<K extends SettingKey>(core: PassCore, key: K): Promise<Settings[K]> {
  if (key === 'autoLockMin') return (await autoLockMinutes(core)) as Settings[K]
  const raw = (await core.env.local.get([key]))[key]
  switch (key) {
    case 'theme': return (raw === 'light' || raw === 'dark' ? raw : 'system') as Settings[K]
    case 'lang': return (typeof raw === 'string' && raw ? raw : 'en') as Settings[K]
    case 'clipSecs': return (raw === undefined || raw === null || !CLIP_OK.includes(Number(raw)) ? DEFAULT_CLIP_SECS : Number(raw)) as Settings[K]
    case 'askReveal': return (raw === true) as Settings[K]
    case 'autofill': return normAutofill(raw) as Settings[K]
    case 'extOffer': case 'extLinkedShown': return (raw === 'done' ? 'done' : '') as Settings[K]
    case OFFER_SNOOZE as K: return (typeof raw === 'number' && raw > 0 ? raw : 0) as Settings[K]
    default: throw new Error(`unknown setting ${String(key)}`)
  }
}
export async function setSetting<K extends SettingKey>(core: PassCore, key: K, value: Settings[K]): Promise<void> {
  if (key === 'autoLockMin') { await setAutoLockMinutes(core, value as number); return }
  let v: unknown = value
  if (key === 'theme') v = value === 'light' || value === 'dark' ? value : 'system'
  else if (key === 'lang') v = typeof value === 'string' && value ? value : 'en'
  else if (key === 'clipSecs') v = CLIP_OK.includes(Number(value)) ? Number(value) : DEFAULT_CLIP_SECS
  else if (key === 'askReveal') v = value === true
  else if (key === 'autofill') v = normAutofill(value)
  else if (key === 'extOffer' || key === 'extLinkedShown') v = value === 'done' ? 'done' : ''
  else if (key === (OFFER_SNOOZE as K)) v = Number(value) > 0 ? Number(value) : 0
  else throw new Error(`unknown setting ${String(key)}`)
  await core.env.local.set({ [key]: v })
}
