// Side-effect import: aborts before any browser starts when a web build this harness uses points at a non-local API (incident 12-16).
// Checks PASS_WEB_DIST (default dist) and dist-<PASS_WEB_PORT|5175>, relative to web/. Entry scripts import it first.
import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { assertLocalBuild } from '../../extension/scripts/guard.mjs'

const root = join(import.meta.dir, '..')
export function guardWebBuilds(): void {
  const dirs = new Set([process.env.PASS_WEB_DIST ?? 'dist', `dist-${process.env.PASS_WEB_PORT ?? 5175}`])
  try { for (const d of dirs) { const p = join(root, d); if (existsSync(p)) assertLocalBuild(p) } } catch (e) { console.error((e as Error).message); process.exit(1) }
}
guardWebBuilds()
