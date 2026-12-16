// Site icons (L1, task 41). Asks the API's icon proxy for a domain's icon with no cookie and no token, keeps each answer (icon or none)
// in memory for the browser session only (chrome.storage.session in the extension, sessionStorage in the web vault, never on disk),
// runs at most 4 requests at a time, and answers undefined (neutral tile) when there is no icon or on any error.
import { API_URL } from '../pass/types.ts'
import { apiRoot } from '../pass/live.ts'

export interface IconStore { get(key: string): Promise<string | undefined>; set(key: string, value: string): Promise<void> }
export interface IconDeps {
  fetch?: typeof fetch
  store?: IconStore
  base?: string
  makeUrl?: (bytes: Uint8Array) => string
  max?: number
}

const KEY = 'bb.siteicons.'
const NONE = '-'
const HOST = /^[a-z0-9]([a-z0-9.-]{0,251}[a-z0-9])?$/

/** The hostname of a website value (a URL or a bare host), lowercase, or undefined when there is none. */
export function iconDomain(site: string | undefined | null): string | undefined {
  const s = (site ?? '').trim()
  if (!s) return undefined
  let host = ''
  try { host = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : 'https://' + s).hostname } catch { return undefined }
  host = host.toLowerCase().replace(/\.$/, '')
  return HOST.test(host) && host.includes('.') ? host : undefined
}

function sessionStore(): IconStore | undefined {
  const g = globalThis as unknown as { chrome?: { storage?: { session?: { get(k: string): Promise<Record<string, unknown>>; set(o: Record<string, unknown>): Promise<void> } } }; browser?: unknown; sessionStorage?: Storage }
  const area = g.chrome?.storage?.session
  if (area) return {
    get: async (k) => { const v = (await area.get(k))[k]; return typeof v === 'string' ? v : undefined },
    set: async (k, v) => { await area.set({ [k]: v }) },
  }
  try {
    const ss = g.sessionStorage
    if (ss) return { get: async (k) => ss.getItem(k) ?? undefined, set: async (k, v) => { ss.setItem(k, v) } }
  } catch { /* storage blocked: memory only */ }
  return undefined
}

const toB64 = (b: Uint8Array): string => { let s = ''; for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000)); return btoa(s) }
const fromB64 = (t: string): Uint8Array => Uint8Array.from(atob(t), (c) => c.charCodeAt(0))
const MAX_BYTES = 64 * 1024

export function createIcons(deps: IconDeps = {}): (domain: string) => Promise<string | undefined> {
  const doFetch = deps.fetch ?? ((...a: Parameters<typeof fetch>) => fetch(...a))
  const max = deps.max ?? 4
  const url = new Map<string, string | undefined>() // domain -> object URL or none (answers only, never errors), this page only
  const flight = new Map<string, Promise<string | undefined>>()
  const waiting: Array<() => void> = []
  let running = 0
  let store: IconStore | undefined
  let storeSet = false
  const getStore = () => { if (!storeSet) { store = deps.store ?? sessionStore(); storeSet = true } return store }
  const mk = deps.makeUrl ?? ((b: Uint8Array) => URL.createObjectURL(new Blob([b as BlobPart], { type: 'image/png' })))

  const slot = async (): Promise<void> => {
    if (running < max) { running++; return }
    await new Promise<void>((r) => waiting.push(r)) // the finishing request hands its slot over
  }
  const release = () => { const n = waiting.shift(); if (n) n(); else running-- }

  async function load(domain: string): Promise<string | undefined> {
    const st = getStore()
    try {
      const kept = await st?.get(KEY + domain)
      if (kept === NONE) { url.set(domain, undefined); return undefined }
      if (kept) { const u = mk(fromB64(kept)); url.set(domain, u); return u }
    } catch { /* unreadable: ask again */ }
    await slot()
    try {
      const base = apiRoot(deps.base ?? API_URL)
      const res = await doFetch(`${base}/api/v1/pass/icons/${encodeURIComponent(domain)}`, { credentials: 'omit', cache: 'default', referrerPolicy: 'no-referrer', headers: { Accept: 'image/png' } })
      if (res.status === 204 || res.status === 404) { await st?.set(KEY + domain, NONE).catch(() => undefined); url.set(domain, undefined); return undefined }
      if (!res.ok) return undefined
      const bytes = new Uint8Array(await res.arrayBuffer())
      if (!bytes.length || bytes.length > MAX_BYTES) return undefined
      await st?.set(KEY + domain, toB64(bytes)).catch(() => undefined)
      const u = mk(bytes); url.set(domain, u); return u
    } catch { return undefined } finally { release() }
  }

  return (domain) => {
    const d = iconDomain(domain)
    if (!d) return Promise.resolve(undefined)
    if (url.has(d)) return Promise.resolve(url.get(d))
    let p = flight.get(d)
    if (!p) {
      p = load(d).catch(() => undefined).finally(() => flight.delete(d))
      flight.set(d, p)
    }
    return p
  }
}

/** The domain's icon as an object URL, or undefined (none yet, none at all, or any error). */
const rawIconFor = createIcons()
const SITE_ICONS_KEY = 'bb-pass-site-icons'
let iconsOff: boolean | undefined
/** The "Show site icons" setting: off means no request and a neutral tile. A localStorage mirror keeps it across page loads (read at the first ask). */
export function setSiteIconsEnabled(on: boolean): void {
  iconsOff = !on
  try { localStorage.setItem(SITE_ICONS_KEY, on ? '1' : '0') } catch { /* no storage: this page only */ }
}
const siteIconsOff = (): boolean => {
  if (iconsOff === undefined) { try { iconsOff = localStorage.getItem(SITE_ICONS_KEY) === '0' } catch { iconsOff = false } }
  return iconsOff
}
export const iconFor: (domain: string) => Promise<string | undefined> = (domain) => (siteIconsOff() ? Promise.resolve(undefined) : rawIconFor(domain))
