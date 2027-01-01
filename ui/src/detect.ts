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

import { plain, USER, PASSWORD, NEW, CODE, NOT_LOGIN } from './field-words.ts'

/** Says user name or email itself, so it stays one even where "password" is written on the field as well. */
const NAMES_USER = /user.?(name|id)|e-?mail|identifier/
const NAMES_PASSWORD = /passw|passphrase|pwd/
const hay = (f: FieldInfo) => plain(`${f.name} ${f.id} ${f.placeholder} ${f.label}`)

export function classify(f: FieldInfo): Role {
  const ac = f.autocomplete.toLowerCase().split(/\s+/)
  const h = hay(f)
  if (f.type === 'password') {
    if (ac.includes('new-password')) return 'new-password'
    if (ac.includes('current-password')) return 'password'
    return /new|confirm|repeat|retype|re-enter|verify/.test(h) || NEW.test(h) ? 'new-password' : 'password'
  }
  if (!['text', 'email', 'tel', 'number', ''].includes(f.type)) return null
  if (ac.includes('one-time-code')) return 'otp'
  if (ac.includes('username') || ac.includes('email')) return 'username'
  // A password made readable with the page's eye is never a user name. Some sites put new-password on the user name itself
  // to stop the browser from filling it: there the name of the field decides, unless it says password as well.
  if (ac.includes('current-password')) return null
  if (ac.includes('new-password') && (NAMES_PASSWORD.test(h) || PASSWORD.test(h) || !(NAMES_USER.test(h) || USER.test(h)))) return null
  if ((NOT_LOGIN.test(h) || /search|query|coupon|promo|captcha|zip|postal|phone|address|city|name_first|first.?name|last.?name/.test(h)) && !(USER.test(h) || /user|login|e-?mail/.test(h))) return null
  // The code on a bank card is read from the card: never a one-time code, whatever the language calls it.
  if (ac.some((a) => a.startsWith('cc-')) || /cvc|cvv|(^|[^a-z])csc([^a-z]|$)/.test(h) ||
    ((f.maxLength === 3 || f.maxLength === 4) && /security.?code|sicherheitscode|code de securite|codigo de seguridad/.test(h))) return null
  if ((/otp|totp|2fa|mfa|one.?time|verification.?code|security.?code|auth.?code/.test(h) || CODE.test(h)) && (f.maxLength === -1 || f.maxLength <= 8)) return 'otp'
  // Hint-less one-time-code fields: numeric 6..8 digit boxes, and a code split over single-character boxes.
  if (f.splitBox && f.maxLength === 1) return 'otp'
  if ((NAMES_PASSWORD.test(h) || PASSWORD.test(h)) && !(NAMES_USER.test(h) || USER.test(h))) return null
  if (USER.test(h) || /user|login|e-?mail|account|identifier|signin|sign-in/.test(h)) return 'username'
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

// ---- the page itself ---- (which site a saved login belongs to: site.ts and list.ts, which the page script never loads)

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

/** Hosts on the never-offer list cover their subdomains. */
export function isNeverOffer(list: string[], pageUrl: string): boolean {
  const b = hostOf(pageUrl)
  return !!b && list.some((h) => b === h || b.endsWith('.' + h))
}
