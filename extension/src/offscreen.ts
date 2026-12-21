// Chrome's service worker has no clipboard: it copies, reads and clears through this offscreen document (reason CLIPBOARD).
// The deadline and the alarm live in the background (clip-clear.ts); this page only does the one operation it is asked.
export type OffscreenClip = { t: 'offscreen-clip'; op: 'write' | 'read'; text?: string }

function withBox<T>(f: (box: HTMLTextAreaElement) => T): T {
  const box = document.createElement('textarea')
  document.body.append(box)
  try { return f(box) } finally { box.remove() }
}
/** An empty selection copies nothing, so the empty clear selects a space and a one-shot copy listener swaps in ''. */
export function write(text: string, doc: Document = document): boolean {
  const box = doc.createElement('textarea')
  doc.body.append(box)
  const swap = (e: ClipboardEvent) => { e.clipboardData?.setData('text/plain', ''); e.preventDefault() }
  try {
    box.value = text === '' ? ' ' : text
    box.select()
    if (text === '') doc.addEventListener('copy', swap, { once: true, capture: true })
    const ok = doc.execCommand('copy')
    doc.removeEventListener('copy', swap, true)
    return ok
  } finally { box.remove() }
}
function read(): string {
  return withBox((box) => { box.focus(); return document.execCommand('paste') ? box.value : (() => { throw new Error('unreadable') })() })
}

chrome.runtime?.onMessage?.addListener((m: OffscreenClip, sender, send) => {
  if (sender.id !== chrome.runtime.id || sender.tab || !m || m.t !== 'offscreen-clip') return false
  try { send({ ok: true, text: m.op === 'write' ? (write(m.text ?? '') ? '' : (() => { throw new Error('copy failed') })()) : read() }) } catch { send({ ok: false }) }
  return false
})
