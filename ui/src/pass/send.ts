// Send links. Every key and crypto step is wasm (session sendCreate/List/Revoke, free sendOpen); this file maps shapes only.
// The link key lives in the returned URL fragment and nowhere else.
import type { PassCore } from './core.ts'
import type { PassApi, SendInfo, SendLink, SessionLike } from './types.ts'

type SendSession = Omit<SessionLike, 'sendCreate' | 'sendList'> & {
  sendCreate?(vaultId: string, itemId: string, expiresSecs: number, maxViews: number | null, password: string | null): Promise<{ id: string; url: string }>
  sendList?(): Promise<Array<Record<string, unknown>>>
}

const need = <T>(f: T | undefined): T => { if (!f) throw new Error('Send links are not available here.'); return f }
/** Seconds or milliseconds since the epoch, either way to milliseconds. */
const ms = (n: number) => (n < 1e12 ? n * 1000 : n)

export const sendCreate = async (core: PassCore, ...[vaultId, itemId, expiresSecs, maxViews, password]: Parameters<PassApi['sendCreate']>): Promise<SendLink> => {
  const s = core.s() as unknown as SendSession
  const r = await need(s.sendCreate?.bind(s))(vaultId, itemId, expiresSecs, maxViews > 0 ? maxViews : null, password || null)
  return { id: r.id, url: r.url, expiresAt: Date.now() + expiresSecs * 1000 }
}

export const sendList = async (core: PassCore): Promise<SendInfo[]> => {
  const s = core.s() as unknown as SendSession
  const rows = await need(s.sendList?.bind(s))()
  return rows.map((r) => {
    const id = String(r.id)
    return {
      id,
      itemTitle: String(r.itemTitle ?? r.item_title ?? ''),
      expiresAt: ms(Number(r.expiresAt ?? r.expires_at ?? 0)),
      maxViews: Number(r.maxViews ?? r.max_views ?? 0) || 0,
      views: Number(r.views ?? 0),
      hasPassword: Boolean(r.hasPassword ?? r.has_password),
    }
  })
}

export const sendRevoke = async (core: PassCore, ...[id]: Parameters<PassApi['sendRevoke']>): Promise<void> => {
  const s = core.s() as unknown as SendSession
  await need(s.sendRevoke?.bind(s))(id)
}

/** The recipient side: no session, no sign-in. */
export const sendOpen = async (core: PassCore, ...[id, key, password]: Parameters<PassApi['sendOpen']>): ReturnType<PassApi['sendOpen']> =>
  need(core.env.sendOpen?.bind(core.env))(id, key, password)
