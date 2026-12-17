// Idle auto-lock and cross-tab lock/sign-out sync.

// minutes 0 = never lock while open (no timer). The deadline is also checked on visibilitychange and focus,
// because background tabs throttle timers; a passed deadline locks at once.
import { IMMEDIATE_LOCK_MIN } from '../../ui/src/pass/types.ts'

const MAX_DELAY_MS = 2_000_000_000

export function autoLock({ onLock }: { onLock: () => void }) {
  let timer: ReturnType<typeof setTimeout> | undefined
  let minutes = 0
  let deadline = 0 // 0 = none armed

  const clear = () => {
    if (timer !== undefined) clearTimeout(timer)
    timer = undefined
  }
  const cancel = () => {
    clear()
    deadline = 0
  }
  const fire = () => {
    cancel()
    onLock()
  }
  // setTimeout's delay is a signed 32-bit int (about 24.8 days): a longer one fires at once. 30 days is the default, so a timer
  // runs in slices of at most MAX_DELAY_MS and locks only when the deadline is reached.
  const tick = () => {
    const left = deadline - Date.now()
    if (left <= 0) fire()
    else timer = setTimeout(tick, Math.min(left, MAX_DELAY_MS))
  }
  const arm = () => {
    clear()
    deadline = Date.now() + minutes * 60_000
    timer = setTimeout(tick, Math.min(minutes * 60_000, MAX_DELAY_MS))
  }
  const schedule = (min: number) => {
    cancel()
    minutes = Number.isFinite(min) && min > 0 ? min : 0
    if (minutes > 0) arm()
  }
  const activity = () => {
    if (deadline !== 0) arm()
  }
  const check = () => {
    if (deadline !== 0 && Date.now() >= deadline) fire()
  }
  // "Immediately" (the shortest preset) locks the moment the tab is hidden.
  const leave = () => {
    if (deadline !== 0 && minutes <= IMMEDIATE_LOCK_MIN) fire()
  }
  const onVisibility = () => {
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') leave()
    else check()
  }
  document.addEventListener('visibilitychange', onVisibility)
  window.addEventListener('focus', check)
  const dispose = () => {
    cancel()
    document.removeEventListener('visibilitychange', onVisibility)
    window.removeEventListener('focus', check)
    }
  return { schedule, cancel, activity, dispose }
}

export type TabMsg = { t: 'lock' } | { t: 'signed-out' } | { t: 'unlocked' }

// 'unlocked' only refreshes other tabs' lock screens; it never carries a key.
export function tabSync({ onLock, onSignedOut, onUnlocked }: {
  onLock: () => void
  onSignedOut: () => void
  onUnlocked?: () => void
}) {
  const ch = new BroadcastChannel('bb-pass')
  ch.onmessage = (e: MessageEvent) => {
    const d = e.data
    if (d === null || typeof d !== 'object') return
    if (d.t === 'lock') onLock()
    else if (d.t === 'signed-out') onSignedOut()
    else if (d.t === 'unlocked') onUnlocked?.()
  }
  const send = (m: TabMsg) => ch.postMessage(m)
  return {
    lock: () => send({ t: 'lock' }),
    signedOut: () => send({ t: 'signed-out' }),
    unlocked: () => send({ t: 'unlocked' }),
    close: () => ch.close(),
  }
}
