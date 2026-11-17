// Every copy in the app goes through here: write, keep the session alive, tell the user.
import type { PassApi } from '../pass.ts'
import { toast } from './dom.ts'

export async function copyText(pass: PassApi, text: string, label: string): Promise<void> {
  await navigator.clipboard.writeText(text)
  void pass.touch()
  toast(label ? `${label} copied` : 'Copied')
}

/** Best effort: overwrite the clipboard (the shell calls it on lock). */
export async function clearClipboardNow(): Promise<void> {
  try { await navigator.clipboard.writeText('') } catch { /* no permission or no focus */ }
}
