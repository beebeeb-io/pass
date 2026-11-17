// RFC 6238 one-time codes for the popup ring. Same inputs as core's Totp::parse: a bare base32 secret or an
// otpauth:// URI. Runs on WebCrypto, so the secret never leaves the popup.
const B32 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'

export function base32(s: string): Uint8Array {
  const clean = s.replace(/[\s=-]/g, '').toUpperCase()
  const out: number[] = []
  let bits = 0, acc = 0
  for (const c of clean) {
    const v = B32.indexOf(c)
    if (v < 0) throw new Error('bad base32')
    acc = (acc << 5) | v; bits += 5
    if (bits >= 8) { bits -= 8; out.push((acc >> bits) & 0xff) }
  }
  return new Uint8Array(out)
}

export interface TotpParams { secret: Uint8Array; period: number; digits: number; algo: 'SHA-1' | 'SHA-256' | 'SHA-512' }
export function parseTotp(input: string): TotpParams {
  const t = input.trim()
  let secret = t, period = 30, digits = 6, algo: TotpParams['algo'] = 'SHA-1'
  if (/^otpauth:\/\//i.test(t)) {
    const q = new URL(t).searchParams
    secret = q.get('secret') ?? ''
    period = Number(q.get('period')) || 30
    digits = Number(q.get('digits')) || 6
    const a = (q.get('algorithm') ?? 'SHA1').toUpperCase()
    algo = a === 'SHA256' ? 'SHA-256' : a === 'SHA512' ? 'SHA-512' : 'SHA-1'
  }
  const key = base32(secret)
  if (!key.length) throw new Error('empty secret')
  return { secret: key, period, digits, algo }
}

export async function totpState(input: string, nowMs = Date.now()): Promise<{ code: string; remaining: number; period: number }> {
  const p = parseTotp(input)
  const sec = Math.floor(nowMs / 1000)
  const counter = Math.floor(sec / p.period)
  const msg = new Uint8Array(8)
  new DataView(msg.buffer).setUint32(4, counter >>> 0)
  new DataView(msg.buffer).setUint32(0, Math.floor(counter / 2 ** 32))
  const key = await crypto.subtle.importKey('raw', p.secret as BufferSource, { name: 'HMAC', hash: p.algo }, false, ['sign'])
  const mac = new Uint8Array(await crypto.subtle.sign('HMAC', key, msg))
  const o = mac[mac.length - 1]! & 15
  const bin = ((mac[o]! & 0x7f) << 24) | (mac[o + 1]! << 16) | (mac[o + 2]! << 8) | mac[o + 3]!
  return { code: String(bin % 10 ** p.digits).padStart(p.digits, '0'), remaining: p.period - (sec % p.period), period: p.period }
}

/** "482913" -> "482 913" for display (copy uses the plain code). */
export const groupCode = (c: string) => (c.length === 6 ? `${c.slice(0, 3)} ${c.slice(3)}` : c.length === 8 ? `${c.slice(0, 4)} ${c.slice(4)}` : c)
