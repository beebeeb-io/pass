// "Lock when the computer sleeps" (Settings.lockOnSleep, default on): chrome.idle reports "locked" when the screen locks or the
// computer sleeps; the vault locks then. The setting is read at the moment of the event, so a change counts at once. Idle
// ("no input for a while") is not a lock: the auto-lock setting owns that.
import { normLockOnSleep } from '../../ui/src/pass/settings.ts'

export interface IdleLockDeps {
  idle: { onStateChanged: { addListener(cb: (state: string) => void): void } }
  /** The persistent shared settings (chrome.storage.local). */
  settings: { get(keys: string[]): Promise<Record<string, unknown>> }
  pass: { state(): Promise<string>; lock(): Promise<void> }
}

export function createIdleLock(d: IdleLockDeps): { onState(state: string): Promise<boolean> } {
  /** True when it locked. */
  async function onState(state: string): Promise<boolean> {
    if (state !== 'locked') return false
    try {
      if (!normLockOnSleep((await d.settings.get(['lockOnSleep'])).lockOnSleep)) return false
      if ((await d.pass.state()) !== 'unlocked') return false
      await d.pass.lock()
      return true
    } catch { return false }
  }
  d.idle.onStateChanged.addListener((s) => void onState(s))
  return { onState }
}
