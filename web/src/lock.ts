// Idle auto-lock and cross-tab lock. Minimal (wave 3 finishes them).
export function autoLock({ onLock }: { onLock: () => void }) {
  let timer: ReturnType<typeof setTimeout> | undefined
  let minutes = 0
  const cancel = () => { if (timer) clearTimeout(timer); timer = undefined }
  const schedule = (min: number) => {
    cancel()
    minutes = min
    if (min > 0) timer = setTimeout(onLock, min * 60_000)
  }
  const activity = () => { if (timer) schedule(minutes) }
  return { schedule, cancel, activity, dispose: cancel }
}

export function tabSync({ onLock, onSignedOut }: { onLock: () => void; onSignedOut: () => void }) {
  const ch = new BroadcastChannel('bb-pass')
  ch.onmessage = (e) => {
    if (e.data?.t === 'lock') onLock()
    else if (e.data?.t === 'signed-out') onSignedOut()
  }
  return {
    lock: () => ch.postMessage({ t: 'lock' }),
    signedOut: () => ch.postMessage({ t: 'signed-out' }),
    close: () => ch.close(),
  }
}
