// Which site a page belongs to, for matching saved logins. Pure strings, no DOM and no chrome API, and the
// suffix rules are built on the first question so the extension's content script never loads them.
import { fillableUrl } from './detect.ts'
import { RULES } from './psl.ts'

export type Tier = 'page' | 'host' | 'site'

let ruleSet: Set<string> | null = null

function rules(): Set<string> {
  if (!ruleSet) ruleSet = new Set(RULES.split(' '))
  return ruleSet
}

function isIP(h: string): boolean {
  if (h.includes(':')) return true
  const parts = h.split('.')
  return parts.length === 4 && parts.every((p) => p !== '' && /^[0-9]+$/.test(p))
}

/** Lowercase, ASCII host (non-ASCII labels as browsers write them), no trailing dot and no IPv6 brackets. */
function cleanHost(host: string): string {
  let h = host.trim().toLowerCase().replace(/\.$/, '')
  if (h.startsWith('[') && h.endsWith(']')) h = h.slice(1, -1)
  if (h === '') return ''
  if (/[^\x00-\x7f]/.test(h)) {
    try { h = h.split('.').map((l) => new URL('https://' + l).hostname).join('.') } catch { return '' }
  }
  return h
}

function effectivePort(u: URL): number {
  if (u.port) return Number(u.port)
  switch (u.protocol) {
    case 'https:': case 'wss:': return 443
    case 'http:': case 'ws:': return 80
    default: return 0
  }
}

function trimSlashes(path: string): string {
  let p = path
  while (p.endsWith('/')) p = p.slice(0, -1)
  return p
}

/** Drop "www." unless what is left is a public suffix itself (www.github.io is a person's page, not github.io). */
function stripWww(host: string): string {
  const bare = host.replace(/^www\./, '')
  return bare !== host && bare !== '' && !isPublicSuffix(bare) ? bare : host
}

function parseSaved(saved: string): { host: string; scheme: string; port: number; path: string } | null {
  let s = saved.trim()
  if (!s) return null
  s = s.replace(/^([a-z][a-z0-9+.-]*:\/\/)?\*\./i, '$1')
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(s)) s = 'https://' + s
  try {
    const u = new URL(s)
    if (u.protocol !== 'https:' && u.protocol !== 'http:') return null // androidapp://com.shop.app names an app, not a website
    const host = stripWww(cleanHost(u.hostname))
    if (!host) return null
    return { host, scheme: u.protocol.replace(':', '').toLowerCase(), port: effectivePort(u), path: trimSlashes(u.pathname) }
  } catch { return null }
}

/** How many of the host's labels are its public suffix, as on the iPhone: longest rule wins, an exception beats its
 *  wildcard, any other last label is a suffix by itself. Host is lowercase, no empty label. */
function labelCount(host: string): number {
  const labels = host.split('.')
  const set = rules()
  for (let i = 0; i < labels.length; i++) {
    const rest = labels.slice(i).join('.')
    if (set.has('!' + rest)) return labels.length - i - 1
    if (set.has(rest)) return labels.length - i
    if (i + 1 < labels.length && set.has('*.' + labels.slice(i + 1).join('.'))) return labels.length - i
  }
  return 1
}

/** What one owner has: the registrable domain, or null for an IP, localhost and a suffix itself. */
export function siteOf(host: string): string | null {
  const h = cleanHost(host)
  if (!h || isIP(h)) return null
  const labels = h.split('.')
  if (labels.length < 2 || labels.some((l) => l === '')) return null
  const n = labelCount(h)
  if (n >= labels.length) return null
  return labels.slice(labels.length - n - 1).join('.')
}

export function isPublicSuffix(host: string): boolean {
  const h = cleanHost(host)
  return h.includes('.') && !isIP(h) && siteOf(h) === null
}

/** The host a saved website stands for, without "www." and "*.". */
export function savedHost(saved: string): string {
  return parseSaved(saved)?.host ?? ''
}

/** The saved path in front of the page path on a whole step (an empty saved path is in front of every path). */
function pathCovers(savedPath: string, pagePath: string): boolean {
  if (savedPath === '') return true
  return pagePath === savedPath || pagePath.startsWith(savedPath + '/')
}

export function tier(saved: string, pageUrl: string): Tier | null {
  if (!fillableUrl(pageUrl)) return null
  const s = parseSaved(saved)
  if (!s) return null
  let p: URL
  try { p = new URL(pageUrl) } catch { return null }
  const pageHost = stripWww(cleanHost(p.hostname))
  if (!pageHost) return null
  if (s.host === pageHost) {
    const pageScheme = p.protocol.replace(':', '').toLowerCase()
    if (s.scheme === pageScheme && s.port === effectivePort(p) && pathCovers(s.path, trimSlashes(p.pathname))) return 'page'
    return 'host'
  }
  if (isPublicSuffix(s.host)) return null
  const a = siteOf(s.host)
  const b = siteOf(pageHost)
  return a !== null && a === b ? 'site' : null
}
