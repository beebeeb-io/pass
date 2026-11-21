// Auto-lock "Immediately": lock as soon as the vault tab is hidden or the popup closes. chrome.alarms cannot do
// less than 30 s, so the alarm is only the fallback.
import { IMMEDIATE_LOCK_MIN } from '../../ui/src/pass/types.ts'

interface Locker { autoLockMinutes(): Promise<number>; lock(): Promise<unknown> }

export function lockOnLeave(pass: Locker, target: { addEventListener(t: string, f: () => void): void } | undefined = typeof window === 'undefined' ? undefined : window): void {
  if (!target || typeof document === 'undefined') return // no page (tests)
  const leave = () => {
    void pass.autoLockMinutes().then((m) => (m === IMMEDIATE_LOCK_MIN ? pass.lock() : undefined)).catch(() => undefined)
  }
  target.addEventListener('pagehide', leave)
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') leave() })
  target.addEventListener('blur', leave)
}
