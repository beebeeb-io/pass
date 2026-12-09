// Chrome's service worker has no clipboard: it copies, reads and clears through this offscreen document (reason CLIPBOARD).
// The deadline and the alarm live in the background (clip-clear.ts); this page only does the one operation it is asked.
export type OffscreenClip = { t: 'offscreen-clip'; op: 'write' | 'read'; text?: string }

function withBox<T>(f: (box: HTMLTextAreaElement) => T): T {
  const box = document.createElement('textarea')
  document.body.append(box)
  try { return f(box) } finally { box.remove() }
}
function write(text: string): boolean {
  return withBox((box) => { box.value = text; box.select(); return document.execCommand('copy') })
}
function read(): string {
  return withBox((box) => { box.focus(); return document.execCommand('paste') ? box.value : (() => { throw new Error('unreadable') })() })
}

chrome.runtime.onMessage.addListener((m: OffscreenClip, sender, send) => {
  if (sender.id !== chrome.runtime.id || sender.tab || !m || m.t !== 'offscreen-clip') return false
  try { send({ ok: true, text: m.op === 'write' ? (write(m.text ?? '') ? '' : (() => { throw new Error('copy failed') })()) : read() }) } catch { send({ ok: false }) }
  return false
})
