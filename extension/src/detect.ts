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

/** A saved URL matches when the page host equals it or is a subdomain of it. Exact scheme is not required. */
export function urlMatches(itemUrl: string, pageUrl: string): boolean {
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(itemUrl) ? itemUrl : `https://${itemUrl}`
  const a = hostOf(withScheme), b = hostOf(pageUrl)
  if (!a || !b || !fillableUrl(pageUrl)) return false
  return b === a || b.endsWith('.' + a)
}

/** Hosts on the never-offer list cover their subdomains. */
export function isNeverOffer(list: string[], pageUrl: string): boolean {
  const b = hostOf(pageUrl)
  return !!b && list.some((h) => b === h || b.endsWith('.' + h))
}
