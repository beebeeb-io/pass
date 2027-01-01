// The web host's side of the browser extension: which browser this is, and whether the extension answers its hello.
// This is the only file that calls chrome.runtime. The extension answers {installed, version} to the page and nothing
// else; its manifest lets only pass.beebeeb.io (and localhost in dev builds) send it messages.
import { EXTENSION_STORE } from '../../ui/src/extension-store.ts'
import type { ExtensionHook } from '../../ui/src/app/ctx.ts'

declare const chrome: { runtime?: { sendMessage?: (id: string, msg: unknown, cb: (r: unknown) => void) => void; lastError?: unknown } } | undefined

const HELLO_TIMEOUT_MS = 1500

interface Nav { userAgent: string; userAgentData?: { brands?: { brand: string }[] } }

/** `navigator.userAgentData.brands` first, then the UA string. Firefox has no brands; anything but Chrome, Edge and Firefox is 'other'. */
export function detectBrowser(nav: Nav = navigator as Nav): 'chrome' | 'edge' | 'firefox' | 'other' {
  const brands = (nav.userAgentData?.brands ?? []).map((b) => b.brand)
  if (brands.length) {
    if (brands.some((b) => /edge/i.test(b))) return 'edge'
    if (brands.some((b) => /opera|brave|vivaldi/i.test(b))) return 'other'
    return brands.some((b) => b === 'Google Chrome') ? 'chrome' : 'other'
  }
  const ua = nav.userAgent
  if (/\bEdg\//.test(ua)) return 'edge'
  if (/\bFirefox\//.test(ua)) return 'firefox'
  return /\bChrome\//.test(ua) && !/OPR\/|Vivaldi|Brave/.test(ua) ? 'chrome' : 'other'
}

/** Asks one extension ID for its hello; false on no answer, an error or the timeout. */
function hello(id: string): Promise<boolean> {
  return new Promise((resolve) => {
    const timer = setTimeout(() => resolve(false), HELLO_TIMEOUT_MS)
    const done = (ok: boolean) => { clearTimeout(timer); resolve(ok) }
    try {
      chrome!.runtime!.sendMessage!(id, { type: 'bb-pass-hello' }, (r) => {
        void chrome?.runtime?.lastError // read it so Chrome does not log "Unchecked runtime.lastError"
        done(!!r && typeof r === 'object' && (r as { installed?: unknown }).installed === true)
      })
    } catch { done(false) }
  })
}

/** True when any known extension ID (Chrome and Edge IDs can differ) answers. False when chrome.runtime is absent. */
async function installed(): Promise<boolean> {
  if (typeof chrome === 'undefined' || typeof chrome.runtime?.sendMessage !== 'function') return false
  const ids = [...new Set([EXTENSION_STORE.chrome.id, EXTENSION_STORE.edge.id].filter(Boolean))]
  return (await Promise.all(ids.map(hello))).some(Boolean)
}

export const extension: ExtensionHook = { browser: () => detectBrowser(), installed }
