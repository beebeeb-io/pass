// Pure helpers of the popup list: no DOM, so they are tested directly (test/popup-shell.test.ts).

/** An item created less than this long ago, and not used since, says "Added just now". */
export const JUST_ADDED_MS = 10 * 60 * 1000

/** The health count on the menu row and the bar: capped at 99+. */
export const capCount = (n: number): string => (n > 99 ? '99+' : String(n))

/** "12 min ago", "2 h ago", "3 d ago". */
export function ago(at: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - at) / 1000))
  if (s < 60) return 'just now'
  if (s < 3600) return `${Math.round(s / 60)} min ago`
  if (s < 86400) return `${Math.round(s / 3600)} h ago`
  return `${Math.round(s / 86400)} d ago`
}

/** The second line of a Recent row: "Added just now" for a new item nobody used yet, else (Recent tab) "Used 12 min ago"; undefined = the usual subtitle. */
export function recentTag(created: number, usedAt: number, withUsed: boolean, now = Date.now()): string | undefined {
  if (created > 0 && now - created < JUST_ADDED_MS && usedAt <= created) return 'Added just now'
  return withUsed && usedAt > 0 ? `Used ${ago(usedAt, now)}` : undefined
}

/** Day section of the Recent tab. */
export function dayLabel(at: number, now = Date.now()): string {
  const d = new Date(now); d.setHours(0, 0, 0, 0)
  const today = d.getTime()
  return at >= today ? 'Today' : at >= today - 86400000 ? 'Yesterday' : 'Earlier'
}

/** The site of a tab URL for "Suggested for tidewell.dev": host without www., or '' when it is no web page. */
export function siteOf(url: string): string {
  try { const u = new URL(url); return /^https?:$/.test(u.protocol) ? u.hostname.replace(/^www\./, '') : '' } catch { return '' }
}
