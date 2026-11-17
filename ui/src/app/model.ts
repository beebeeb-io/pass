// Pure helpers for the full-tab app (no DOM, no chrome.*).
import type { ImportFormat, ImportPreview } from '../pass.ts'

export const IMPORT_FORMATS: { id: ImportFormat; label: string; accept: string }[] = [
  { id: '1pux', label: '1Password (.1pux)', accept: '.1pux' },
  { id: '1password-csv', label: '1Password (CSV)', accept: '.csv,text/csv' },
  { id: 'bitwarden-json', label: 'Bitwarden (JSON)', accept: '.json,application/json' },
  { id: 'chrome-csv', label: 'Chrome / browser passwords (CSV)', accept: '.csv,text/csv' },
]

/** The commit button text: what will be added, and the skips that will not be. */
export function importLine(p: ImportPreview, vaultName: string): string {
  if (p.total === 0) return 'Nothing to import'
  const skip = p.skipped.length
  return `Import ${p.total} item${p.total === 1 ? '' : 's'} into ${vaultName}${skip ? ` (${skip} skipped)` : ''}`
}

export const genLengthOk = (n: number) => Number.isInteger(n) && n >= 8 && n <= 40

export function strengthLabel(bits: number): string {
  const b = Math.round(bits)
  const word = bits < 50 ? 'Weak' : bits < 70 ? 'Fair' : bits < 100 ? 'Strong' : 'Very strong'
  return `${word} · ${b} bits`
}
