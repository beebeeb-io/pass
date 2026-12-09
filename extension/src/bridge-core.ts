// Logic of the Firefox web-app bridge, kept apart from the content script entry (external-bridge.ts) so tests can import it.
import { externalReply, HELLO } from './external.ts'

export const PAGE_SRC = 'bb-pass-page'
export const EXT_SRC = 'bb-pass-ext'

/** Match list of the bridge content script from a getManifest() result. Chrome reports js as relative paths
 * ('external-bridge.js'), Firefox as full URLs ('moz-extension://<id>/external-bridge.js'): match by suffix. */
export function bridgeMatches(m: { content_scripts?: { js?: string[]; matches?: string[] }[] }): string[] {
  return m.content_scripts?.find((c) => c.js?.some((j) => j.endsWith('external-bridge.js')))?.matches ?? []
}

/** The postMessage answer for one window message, or undefined (wrong origin or source, wrong shape). */
export function bridgeReply(data: unknown, origin: string, fromSelf: boolean, matches: string[], version: string): { source: string; id: unknown; installed: true; version: string } | undefined {
  if (!fromSelf || typeof data !== 'object' || data === null) return undefined
  const d = data as { source?: unknown; type?: unknown; id?: unknown }
  if (d.source !== PAGE_SRC) return undefined
  const r = externalReply({ type: d.type }, origin, matches, version)
  if (!r || d.type !== HELLO) return undefined
  return { source: EXT_SRC, id: d.id, ...r }
}
