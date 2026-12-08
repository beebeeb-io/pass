// Firefox has no externally_connectable. This content script runs on the Beebeeb web app origins only (its manifest
// entry is built from the same match list) and answers the page's hello over window.postMessage, with the same
// origin check and the same {installed, version} answer as external.ts. It never touches the session or the vault.
import { externalReply, HELLO } from './external.ts'

export const PAGE_SRC = 'bb-pass-page'
export const EXT_SRC = 'bb-pass-ext'

/** The postMessage answer for one window message, or undefined (wrong origin or source, wrong shape). */
export function bridgeReply(data: unknown, origin: string, fromSelf: boolean, matches: string[], version: string): { source: string; id: unknown; installed: true; version: string } | undefined {
  if (!fromSelf || typeof data !== 'object' || data === null) return undefined
  const d = data as { source?: unknown; type?: unknown; id?: unknown }
  if (d.source !== PAGE_SRC) return undefined
  const r = externalReply({ type: d.type }, origin, matches, version)
  if (!r || d.type !== HELLO) return undefined
  return { source: EXT_SRC, id: d.id, ...r }
}

export function listenBridge(): void {
  const m = chrome.runtime.getManifest()
  const matches = m.content_scripts?.find((c) => c.js?.includes('external-bridge.js'))?.matches ?? []
  window.addEventListener('message', (e: MessageEvent) => {
    const reply = bridgeReply(e.data, e.origin, e.source === window, matches, m.version)
    if (reply) window.postMessage(reply, location.origin)
  })
}

if (typeof window !== 'undefined' && typeof chrome !== 'undefined' && chrome.runtime) listenBridge()
