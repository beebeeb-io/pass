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
  credsInForm?: boolean // the form (or page) also holds a password or username-like field (set by the content script)
  splitBox?: boolean // one of a run of 4..8 adjacent single-character inputs (set by the content script)
}
/** On a field that asks for the existing account password, hidden or readable: it is typed now, so Beebeeb Pass never fills
 *  it and never saves what is in it. */
export const CONFIRM_MARK = 'data-bb-confirm'
export type Role = 'username' | 'password' | 'new-password' | 'otp' | null

/** Says user name or email itself, so it stays one even where "password" is written on the field as well. */
const NAMES_USER = /user.?(name|id)|e-?mail|identifier/
const NAMES_PASSWORD = /passw|passphrase|pwd/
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
  // A password made readable with the page's eye is never a user name. Some sites put new-password on the user name itself
  // to stop the browser from filling it: there the name of the field decides, unless it says password as well.
  if (ac.includes('current-password')) return null
  if (ac.includes('new-password') && (NAMES_PASSWORD.test(h) || !NAMES_USER.test(h))) return null
  if (/search|query|coupon|promo|captcha|zip|postal|phone|address|city|name_first|first.?name|last.?name/.test(h) && !/user|login|e-?mail/.test(h)) return null
  if (/otp|totp|2fa|mfa|one.?time|verification.?code|security.?code|auth.?code/.test(h) && (f.maxLength === -1 || f.maxLength <= 8)) return 'otp'
  // Hint-less one-time-code fields: numeric 6..8 digit boxes, and a code split over single-character boxes.
  if (f.splitBox && f.maxLength === 1) return 'otp'
  if (NAMES_PASSWORD.test(h) && !NAMES_USER.test(h)) return null
  if (/user|login|e-?mail|account|identifier|signin|sign-in/.test(h)) return 'username'
  if (f.inputMode?.toLowerCase() === 'numeric' && f.maxLength >= 6 && f.maxLength <= 8 && !f.credsInForm) return 'otp'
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

/**
 * A one-time code is offered on the saved host and on its subdomains only (page host == saved host, or page host
 * ends with "." + saved host). Never on a sibling or parent: without a public-suffix list a registrable-domain
 * rule would offer a bank.co.at code on evil.co.at.
 */
export function urlMatchesOtp(itemUrl: string, pageUrl: string): boolean {
  const clean = itemUrl.replace(/^([a-z][a-z0-9+.-]*:\/\/)?\*\./i, '$1')
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(clean) ? clean : `https://${clean}`
  const a = hostOf(withScheme).replace(/^www\./, ''), b = hostOf(pageUrl)
  if (!a || !b || !fillableUrl(pageUrl) || isPublicSuffix(a)) return false
  return b === a || b.endsWith('.' + a) || b === 'www.' + a
}

/** Hosts on the never-offer list cover their subdomains. */
export function isNeverOffer(list: string[], pageUrl: string): boolean {
  const b = hostOf(pageUrl)
  return !!b && list.some((h) => b === h || b.endsWith('.' + h))
}
