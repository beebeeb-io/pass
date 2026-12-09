// Pure field-detection and site-matching rules for the content script. No DOM access here, so every rule
// is testable with plain objects; content.ts maps real inputs to FieldInfo.

export interface FieldInfo {
  type: string // input.type, lower-case
  name: string
  id: string
  autocomplete: string
  placeholder: string
  label: string // aria-label or associated label text
  maxLength: number // -1 when unset
  inputMode?: string // input.inputMode, lower-case
  splitBox?: boolean // one of a run of 4..8 adjacent single-character inputs (set by the content script)
}
export type Role = 'username' | 'password' | 'new-password' | 'otp' | null

const hay = (f: FieldInfo) => `${f.name} ${f.id} ${f.placeholder} ${f.label}`.toLowerCase()

export function classify(f: FieldInfo): Role {
  const ac = f.autocomplete.toLowerCase().split(/\s+/)
  const h = hay(f)
  if (f.type === 'password') {
    if (ac.includes('new-password')) return 'new-password'
    if (ac.includes('current-password')) return 'password'
    return /new|confirm|repeat|retype|re-enter|verify/.test(h) ? 'new-password' : 'password'
  }
  if (!['text', 'email', 'tel', 'number', ''].includes(f.type)) return null
  if (ac.includes('one-time-code')) return 'otp'
  if (ac.includes('username') || ac.includes('email')) return 'username'
  if (/search|query|coupon|promo|captcha|zip|postal|phone|address|city|name_first|first.?name|last.?name/.test(h) && !/user|login|e-?mail/.test(h)) return null
  if (/otp|totp|2fa|mfa|one.?time|verification.?code|security.?code|auth.?code/.test(h) && (f.maxLength === -1 || f.maxLength <= 8)) return 'otp'
  // Hint-less one-time-code fields: numeric 6..8 digit boxes, and a code split over single-character boxes.
  if (f.splitBox && f.maxLength === 1) return 'otp'
  if (f.inputMode?.toLowerCase() === 'numeric' && f.maxLength >= 6 && f.maxLength <= 8 && !/user|login|e-?mail/.test(h)) return 'otp'
  if (/user|login|e-?mail|account|identifier|signin|sign-in/.test(h)) return 'username'
  return null
}

export type FormKind = 'login' | 'signup' | 'none'
/** A form with a current password is a login; one with only new-password fields is a sign-up / password change. */
export function formKind(roles: Role[]): FormKind {
  if (roles.includes('password')) return 'login'
  if (roles.includes('new-password')) return 'signup'
  return 'none'
}

// ---- site matching ----

export function hostOf(url: string): string {
  try { return new URL(url).hostname.toLowerCase().replace(/\.$/, '') } catch { return '' }
}

const isLocal = (h: string) => h === 'localhost' || h === '127.0.0.1' || h.endsWith('.localhost')

/** Only web pages; plain http only on localhost (never fill a password into a cleartext page). */
export function fillableUrl(url: string): boolean {
  try {
    const u = new URL(url)
    return u.protocol === 'https:' || (u.protocol === 'http:' && isLocal(u.hostname))
  } catch { return false }
}

/** Multi-label public suffixes a wildcard must never span (the common ones; a bare TLD is always refused). */
const PUBLIC_SUFFIXES = new Set([
  'co.uk', 'org.uk', 'ac.uk', 'gov.uk', 'me.uk', 'ltd.uk', 'plc.uk', 'com.au', 'net.au', 'org.au', 'edu.au', 'gov.au',
  'co.nz', 'org.nz', 'co.jp', 'ne.jp', 'or.jp', 'ac.jp', 'co.kr', 'or.kr', 'com.br', 'net.br', 'org.br', 'com.cn',
  'net.cn', 'org.cn', 'com.tr', 'com.mx', 'com.ar', 'com.sg', 'com.hk', 'com.tw', 'co.in', 'net.in', 'org.in', 'co.za',
  'org.za', 'co.il', 'co.id', 'com.my', 'com.ph', 'com.vn', 'com.ua', 'com.pl', 'com.ru', 'com.es', 'com.pt', 'com.gr',
  'github.io', 'gitlab.io', 'pages.dev', 'workers.dev', 'netlify.app', 'vercel.app', 'herokuapp.com', 'appspot.com',
  'blogspot.com', 'azurewebsites.net', 'cloudfront.net', 's3.amazonaws.com', 'web.app', 'firebaseapp.com', 'fly.dev',
])

/** Whether `host` is a public suffix (or a bare TLD / single label other than localhost): nobody owns it. */
export function isPublicSuffix(host: string): boolean {
  return !host.includes('.') ? host !== 'localhost' : PUBLIC_SUFFIXES.has(host)
}

/**
 * A saved URL matches a page on the exact same host. Subdomains match only when the item was saved as a wildcard
 * (`*.example.com` or `https://*.example.com`), and never when the wildcard base is a public suffix.
 * Exact scheme is not required.
 */
export function urlMatches(itemUrl: string, pageUrl: string): boolean {
  const wild = /^([a-z][a-z0-9+.-]*:\/\/)?\*\./i.exec(itemUrl)
  const clean = wild ? itemUrl.replace('*.', '') : itemUrl
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(clean) ? clean : `https://${clean}`
  const a = hostOf(withScheme), b = hostOf(pageUrl)
  if (!a || !b || !fillableUrl(pageUrl)) return false
  if (b === a) return true
  return !!wild && !isPublicSuffix(a) && b.endsWith('.' + a)
}

/** eTLD+1 of a host (public-suffix list above), or null for an IP, a single label or a host that is itself a suffix. */
export function registrableDomain(host: string): string | null {
  if (!host || host.includes(':') || /^\d+(\.\d+){3}$/.test(host)) return null
  const labels = host.split('.')
  if (labels.length < 2 || labels.some((l) => !l)) return null
  let i = labels.length - 1
  for (let k = 0; k < labels.length; k++) if (PUBLIC_SUFFIXES.has(labels.slice(k).join('.'))) { i = k; break }
  return i === 0 ? null : labels.slice(i - 1).join('.')
}

/**
 * The iOS rule for one-time codes (SiteMatch.swift): same host, a subdomain either way, or the same registrable
 * domain. Wider than `urlMatches` because a code is useless without the login the user is already on; a code saved
 * for example.com is offered on account.example.com. A public suffix is never a match base.
 */
export function urlMatchesOtp(itemUrl: string, pageUrl: string): boolean {
  const clean = itemUrl.replace(/^([a-z][a-z0-9+.-]*:\/\/)?\*\./i, '$1')
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(clean) ? clean : `https://${clean}`
  const strip = (h: string) => h.replace(/^www\./, '')
  const a = strip(hostOf(withScheme)), b = strip(hostOf(pageUrl))
  if (!a || !b || !fillableUrl(pageUrl) || isPublicSuffix(a)) return false
  if (a === b) return true
  if (isLocal(a) || isLocal(b)) return a.endsWith('.' + b) || b.endsWith('.' + a)
  const ra = registrableDomain(a)
  return !!ra && ra === registrableDomain(b)
}

/** Hosts on the never-offer list cover their subdomains. */
export function isNeverOffer(list: string[], pageUrl: string): boolean {
  const b = hostOf(pageUrl)
  return !!b && list.some((h) => b === h || b.endsWith('.' + h))
}
