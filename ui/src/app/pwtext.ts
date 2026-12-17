// A password drawn so look-alikes cannot be confused: monospace, digits in --pw-digit, symbols in --pw-symbol.
// Built from text nodes and spans only (never innerHTML), so the value cannot inject markup.
export type PwKind = 'letter' | 'digit' | 'symbol'
export const pwKind = (ch: string): PwKind => (/[0-9]/.test(ch) ? 'digit' : /\p{L}/u.test(ch) ? 'letter' : 'symbol')

export function readablePassword(text: string): HTMLElement {
  const el = document.createElement('span')
  el.className = 'pw'
  let run = ''
  let kind: PwKind = 'letter'
  const flush = () => {
    if (!run) return
    if (kind === 'letter') el.append(document.createTextNode(run))
    else {
      const s = document.createElement('span')
      s.className = kind === 'digit' ? 'pw-d' : 'pw-s'
      s.textContent = run
      el.append(s)
    }
    run = ''
  }
  for (const ch of text) {
    const k = pwKind(ch)
    if (k !== kind) { flush(); kind = k }
    run += ch
  }
  flush()
  return el
}
