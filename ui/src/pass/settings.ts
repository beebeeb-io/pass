// Per-device settings in KV: auto-lock, never-offer list; get/set for the rest are task work.
import type { PassCore } from './core.ts'
import { normAutoLock, normHost } from './types.ts'
import type { SettingKey, Settings } from './types.ts'

export async function autoLockMinutes(core: PassCore): Promise<number> {
  await core.loadAutoLock()
  return core.autoLock
}
export async function setAutoLockMinutes(core: PassCore, m: number): Promise<number> {
  core.autoLock = normAutoLock(m)
  core.autoLockLoaded = true
  await core.env.local.set({ autoLockMin: core.autoLock })
  if (core.session?.isUnlocked()) core.touch() // the new timeout counts from now
  return core.autoLock
}

export async function neverOfferList(core: PassCore): Promise<string[]> {
  return (await core.env.local.get(['neverOffer'])).neverOffer ?? []
}
export async function setNeverOffer(core: PassCore, host: string, on: boolean): Promise<string[]> {
  const h = normHost(host)
  if (!h) return neverOfferList(core)
  const cur = (await neverOfferList(core)).filter((x) => normHost(x) !== h)
  const next = on ? [...cur, h].sort() : cur
  await core.env.local.set({ neverOffer: next })
  return next
}

export async function getSetting<K extends SettingKey>(_core: PassCore, _key: K): Promise<Settings[K]> { throw new Error('not implemented') }
export async function setSetting<K extends SettingKey>(_core: PassCore, _key: K, _value: Settings[K]): Promise<void> { throw new Error('not implemented') }
