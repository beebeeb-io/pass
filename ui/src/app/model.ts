// Pure helpers for the full-tab app (no DOM, no chrome.*).
import { t } from '../i18n.ts'
import type { ImportFormatInfo, ImportPreview } from '../pass.ts'

export const IMPORT_MAX_BYTES = 50 * 1024 * 1024

/** Registry entry as the wasm returns it: `needsPassword` is not in the typed ImportFormatInfo. */
export const needsPassword = (f: ImportFormatInfo | undefined): boolean => !!(f as { needsPassword?: boolean } | undefined)?.needsPassword

/** Source group for the picker: the manager name before " (". Same name = one row group. */
export function sourceName(label: string): string { return label.split(' (')[0]!.trim() }

/** Why a read failed: 'encrypted' (an encrypted export of another manager), 'wrongpw', or 'format'. */
export function importErrorKind(msg: string): 'encrypted' | 'wrongpw' | 'format' {
  const m = msg.toLowerCase()
  if (m.includes('encrypted exports are not supported')) return 'encrypted'
  if (m.includes('password') || m.includes('decrypt') || m.includes('credentials') || m.includes('hmac')) return 'wrongpw'
  return 'format'
}

const COUNT_KEYS = ['login', 'card', 'identity', 'note', 'password', 'custom', 'wifi', 'ssh', 'passport', 'driver_licence', 'api_credential', 'document', 'passkey']

/** A name in the middle of a line: small letters, but SSH, API and Wi-Fi keep their capitals. */
const low = (s: string): string => (/^(SSH|API|Wi-Fi)/.test(s) ? s : s.toLowerCase())

/** "3 logins, 2 notes, 1 other": every created item is counted, so the parts add up to p.total. */
export function importCounts(p: ImportPreview): string {
  const c = p.counts as Record<string, number | undefined>
  const parts = COUNT_KEYS.filter((k) => (c[k] ?? 0) > 0).map((k) => `${c[k]} ${low(t(c[k] === 1 ? `import.count.${k}.one` : `import.count.${k}`))}`)
  const other = Object.entries(c).filter(([k, n]) => !COUNT_KEYS.includes(k) && (n ?? 0) > 0).reduce((a, [, n]) => a + (n ?? 0), 0)
  if (other) parts.push(`${other} ${low(t('import.count.other'))}`)
  return parts.join(', ')
}

/** The commit button text: what will be added, and the skips that will not be. */
export function importLine(p: ImportPreview, vaultName: string): string {
  if (p.total === 0) return t('import.nothing')
  const line = p.total === 1 ? t('import.commit.one', { vault: vaultName }) : t('import.commit', { n: p.total, vault: vaultName })
  return p.skipped.length ? t('import.commit.skip', { line, skip: p.skipped.length }) : line
}

const csvCell = (s: string): string => {
  // A leading = + - @ would run as a formula in a spreadsheet.
  const safe = /^[=+\-@\t\r]/.test(s) ? `'${s}` : s
  return /[",\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe
}
/** Skipped items as CSV: title and reason only, never a secret. */
export function skippedCsv(rows: { label: string; reason: string }[]): string {
  return [[t('import.csv.title'), t('import.csv.reason')], ...rows.map((r) => [r.label, r.reason])]
    .map((r) => r.map(csvCell).join(',')).join('\r\n') + '\r\n'
}

export const genLengthOk = (n: number) => Number.isInteger(n) && n >= 8 && n <= 40

export function strengthLabel(bits: number): string {
  const b = Math.round(bits)
  const word = bits < 50 ? 'Weak' : bits < 70 ? 'Fair' : bits < 100 ? 'Strong' : 'Very strong'
  return `${word} · ${b} bits`
}
