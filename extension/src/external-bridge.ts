// Firefox has no externally_connectable. This content script runs on the Beebeeb web app origins only (its manifest
// entry is built from the same match list) and answers the page's hello over window.postMessage, with the same
// origin check and the same {installed, version} answer as external.ts. It never touches the session or the vault.
// Content scripts are classic scripts: build.ts bundles this file as an IIFE, so it must have no export. Logic lives in bridge-core.ts.
import { bridgeReply } from './bridge-core.ts'

function listenBridge(): void {
  const m = chrome.runtime.getManifest()
  const matches = m.content_scripts?.find((c) => c.js?.includes('external-bridge.js'))?.matches ?? []
  window.addEventListener('message', (e: MessageEvent) => {
    const reply = bridgeReply(e.data, e.origin, e.source === window, matches, m.version)
    if (reply) window.postMessage(reply, location.origin)
  })
}

if (typeof window !== 'undefined' && typeof chrome !== 'undefined' && chrome.runtime) listenBridge()
