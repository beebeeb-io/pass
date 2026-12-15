// Every copy in the app goes through here: write, keep the session alive, tell the user, clear later.
import type { PassApi } from '../pass.ts'
import { toast } from './dom.ts'

export const DEFAULT_CLIP_SECS = 30

export interface ClipDeps {
  write(text: string): Promise<void>
  hasFocus(): boolean
  secs(): number
  toast(msg: string): void
  setTimer(fn: () => void, ms: number): unknown
  clearTimer(t: unknown): void
}

/** Pure timer logic: injectable clipboard, focus, clock and setting. */
export function createClipboard(d: ClipDeps) {
  let timer: unknown
  let wrote = false // this page wrote the last clipboard value, and it is a secret

  const cancel = () => { if (timer !== undefined) { d.clearTimer(timer); timer = undefined } }
  const clearNow = async (): Promise<void> => {
    cancel()
    if (!wrote || !d.hasFocus()) return
    try { await d.write(''); wrote = false } catch { /* no permission or no focus */ }
  }

  return {
    /** A secret (password, code, card number, PIN, note body) clears after the delay; a non-secret (username, email, website, name) stays, and also stops a pending clear of an earlier secret. Default: secret. */
    async copy(pass: PassApi, text: string, label: string, secret = true): Promise<void> {
      await d.write(text)
      wrote = secret
      void pass.touch()
      cancel()
      if (!secret) { d.toast(`Copied ${label}`); return }
      const n = d.secs()
      const secs = Number.isFinite(n) && n > 0 ? n : 0
      d.toast(secs > 0 ? `Copied ${label}, clears in ${secs} s` : `Copied ${label}`)
      if (secs > 0) timer = d.setTimer(() => { timer = undefined; void clearNow() }, secs * 1000)
    },
    clearNow,
  }
}

let getClipSecs: () => number = () => DEFAULT_CLIP_SECS
/** The shell passes a getter that reads the `clipSecs` setting. */
export function setClipSecsGetter(fn: () => number) { getClipSecs = fn }

const inst = createClipboard({
  write: (t) => navigator.clipboard.writeText(t),
  hasFocus: () => document.hasFocus(),
  secs: () => getClipSecs(),
  toast,
  setTimer: (fn, ms) => setTimeout(fn, ms),
  clearTimer: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
})

export const copyText = (pass: PassApi, text: string, label: string, secret = true): Promise<void> => inst.copy(pass, text, label, secret)

/** Clear at once when this page wrote the clipboard and has focus (the shell calls it on lock). */
export const clearClipboardNow = (): Promise<void> => inst.clearNow()
