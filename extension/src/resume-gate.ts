// Wraps the Pass object the broker and alarms use: every call waits for the worker-start resume, so nothing sees "locked" for the
// moment the session is being restored. Hooks that only register a callback pass straight through. A sign-out also wipes the resume record.
const PASS_THROUGH = new Set(['onLock', 'onTouch'])

export function gate<T extends object>(pass: T, ready: () => Promise<unknown>, onSignOut: () => unknown): T {
  return new Proxy(pass, {
    get(t, k) {
      const v = Reflect.get(t, k, t)
      if (typeof v !== 'function' || typeof k !== 'string' || PASS_THROUGH.has(k)) return v
      return async (...a: unknown[]) => {
        await ready()
        if (k === 'signOut') await onSignOut()
        return v.apply(t, a)
      }
    },
  })
}
