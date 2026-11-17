// The broker between the service worker's one Pass session and its two kinds of callers. Kept free of chrome.* globals
// (everything comes in through `Host`) so the sender rules can be tested with plain objects.
import { DEFAULT_GEN, Locked, loginCreds } from '../../ui/src/pass.ts'
import type { KV, Pass } from '../../ui/src/pass.ts'
import { fillableUrl, hostOf, isNeverOffer, urlMatches } from '../../ui/src/detect.ts'
import { PICK_OPS, POPUP_OPS } from './messages.ts'
import type { Msg, Offer, PickTarget, PopupMsg, PopupReply, Reply } from './messages.ts'

/** The parts of chrome.runtime.MessageSender the rules look at. */
export interface Sender { id?: string; url?: string; frameId?: number; tab?: { id?: number; url?: string } }
export interface Host {
  extId: string
  /** Absolute URL of a file in the extension. */
  pageUrl(path: string): string
  store: KV
  /** The active tab of the browser window the user is looking at, when it is a web page we may fill. */
  activeWebTab(): Promise<{ tab: number; url: string } | undefined>
  /** Message one tab's content script. Resolves to its reply. */
  sendToTab(tab: number, msg: unknown): Promise<{ ok: boolean; error?: string } | undefined>
}
export const PENDING_TTL_MS = 120_000

/** `addTo`: the login was filled from another site via "Search all items"; saving means adding this site to it. */
interface Pending { at: number; url: string; username: string; password: string; addTo?: { vaultId: string; id: string } }
interface FilledFrom { at: number; url: string; vaultId: string; id: string }
const fkey = (tab: number) => `filled:${tab}`
const pkey = (tab: number) => `pending:${tab}`

/** Never trust a URL from the page: use the tab URL the browser reports, top frame only. */
function senderUrl(host: Host, s: Sender): string | undefined {
  if (s.id !== host.extId || !s.tab || s.frameId !== 0) return undefined
  const u = s.tab.url ?? s.url
  return u && fillableUrl(u) ? u : undefined
}

const addOffer = (p: Pending, title: string): Offer => ({ kind: 'addurl', username: p.username, title, host: hostOf(p.url) })

async function handle(pass: Pass, store: KV, m: Msg, url: string, tab: number): Promise<Reply> {
  const never = await pass.neverOfferList()
  if (m.t === 'never') {
    await pass.setNeverOffer(hostOf(url), m.on)
    return { ok: true }
  }
  if (isNeverOffer(never, url)) return { ok: true, never: true }
  if (m.t === 'generate') return { ok: true, password: await pass.generate(DEFAULT_GEN) }
  if (m.t === 'list') {
    if ((await pass.state()) !== 'unlocked') return { ok: true, state: await pass.state() }
    const items = (await pass.matches(url)).map((x) => ({
      vaultId: x.vaultId, id: x.row.id, title: x.row.item.title,
      sub: x.row.item.fields.find((f) => f.kind !== 'hidden' && /user|e-?mail/i.test(f.name))?.value ?? '',
    }))
    return { ok: true, state: 'unlocked', items }
  }
  if (m.t === 'fill') return { ok: true, data: await pass.fillData(m.vaultId, m.id, url) }
  if (m.t === 'submitted') {
    if ((await pass.state()) !== 'unlocked' || !m.password) return { ok: true }
    const from = (await store.get([fkey(tab)]))[fkey(tab)] as FilledFrom | undefined
    if (from && Date.now() - from.at < PENDING_TTL_MS && from.url === new URL(url).origin) {
      const hit = await pass.findLogin(from.vaultId, from.id)
      // Only when the form was sent with that item's own password (the user did not type something else).
      if (hit && loginCreds(hit.row.item).password === m.password) {
        const p: Pending = { at: Date.now(), url: from.url, username: m.username, password: m.password, addTo: { vaultId: from.vaultId, id: from.id } }
        await store.set({ [pkey(tab)]: p })
        return { ok: true, offer: addOffer(p, hit.row.item.title) }
      }
    }
    const d = await pass.saveDecision(url, m.username, m.password)
    if (d.kind === 'none') return { ok: true }
    const p: Pending = { at: Date.now(), url: new URL(url).origin, username: m.username, password: m.password }
    await store.set({ [pkey(tab)]: p })
    return { ok: true, offer: d.kind === 'new' ? { kind: 'new', username: m.username } : { kind: 'update', title: d.title, username: m.username } }
  }
  if (m.t === 'pending') {
    const p = (await store.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
    if (!p || Date.now() - p.at > PENDING_TTL_MS || new URL(url).origin !== p.url || (await pass.state()) !== 'unlocked') return { ok: true }
    if (p.addTo) {
      const hit = await pass.findLogin(p.addTo.vaultId, p.addTo.id)
      return hit && !hit.row.item.urls.some((u) => urlMatches(u, url)) ? { ok: true, offer: addOffer(p, hit.row.item.title) } : { ok: true }
    }
    const d = await pass.saveDecision(url, p.username, p.password)
    if (d.kind === 'none') return { ok: true }
    return { ok: true, offer: d.kind === 'new' ? { kind: 'new', username: p.username } : { kind: 'update', title: d.title, username: p.username } }
  }
  if (m.t === 'dismiss') {
    await store.remove([pkey(tab), fkey(tab)])
    return { ok: true }
  }
  if (m.t === 'save') {
    const p = (await store.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
    if (!p || new URL(url).origin !== p.url) throw new Error('nothing to save')
    if (p.addTo) {
      await pass.addSiteTo(url, p.addTo.vaultId, p.addTo.id)
      await store.remove([pkey(tab), fkey(tab)])
      return { ok: true }
    }
    const d = await pass.saveDecision(url, p.username, p.password)
    if (d.kind === 'new') await pass.saveLogin(url, p.username, p.password)
    else if (d.kind === 'update') await pass.updatePassword(url, d.vaultId, d.itemId, p.password)
    await store.remove([pkey(tab)])
    return { ok: true }
  }
  return { ok: false, error: 'unknown message' }
}


/** An extension page: the popup, or vault.html (which opens in a browser tab, so a tab on the sender is fine). A content
 * script's sender.url is the web page, never one of these two extension URLs. */
export function isPopup(host: Host, s: Sender): boolean {
  return s.id === host.extId && !!s.url && (s.url.startsWith(host.pageUrl('popup.html')) || s.url.startsWith(host.pageUrl('vault.html')))
}

const skey = (tab: number) => `site:${tab}`
const LAST = 'lastTab'

/** Where "fill into this tab" goes: the tab the popup sits on, else (vault tab) the web tab the user was last on. */
async function pickTarget(host: Host): Promise<{ tab: number; url: string } | undefined> {
  const a = await host.activeWebTab()
  if (a && fillableUrl(a.url)) return a
  const last = (await host.store.get([LAST]))[LAST] as number | undefined
  if (last === undefined) return undefined
  const site = (await host.store.get([skey(last)]))[skey(last)] as string | undefined
  return site && fillableUrl(site) ? { tab: last, url: site } : undefined
}

async function handlePick(pass: Pass, host: Host, m: PopupMsg): Promise<PopupReply> {
  const t = await pickTarget(host)
  if (m.op === 'pickTarget') return { ok: true, value: t ? ({ host: hostOf(t.url), url: t.url } satisfies PickTarget) : null }
  // fillPick(vaultId, itemId, host): `host` is what the user confirmed; the target must still be that site.
  const [vaultId, itemId, confirmed] = m.args
  if (typeof vaultId !== 'string' || typeof itemId !== 'string' || typeof confirmed !== 'string') return { ok: false, error: 'bad request' }
  if (!t || hostOf(t.url) !== confirmed) return { ok: false, error: 'The tab changed. Pick again.' }
  const hit = await pass.findLogin(vaultId, itemId)
  if (!hit) return { ok: false, error: 'that login no longer exists' }
  const c = loginCreds(hit.row.item)
  const r = await host.sendToTab(t.tab, { t: 'fillpick', origin: new URL(t.url).origin, username: c.username, password: c.password })
  if (!r?.ok) return { ok: false, error: r?.error ?? 'Open the sign-in form on that tab first.' }
  await host.store.set({ [fkey(t.tab)]: { at: Date.now(), url: new URL(t.url).origin, vaultId, id: itemId } satisfies FilledFrom })
  return { ok: true, value: null }
}

async function handlePopup(pass: Pass, host: Host, m: PopupMsg): Promise<PopupReply> {
  if ((PICK_OPS as readonly string[]).includes(m.op)) return handlePick(pass, host, m)
  if (!(POPUP_OPS as readonly string[]).includes(m.op)) return { ok: false, error: 'unknown message' }
  const args = Array.isArray(m.args) ? m.args : []
  return { ok: true, value: await (pass as any)[m.op](...args) }
}

/** The one onMessage handler. Returns true when it will answer asynchronously (chrome's contract). */
export function createBroker(pass: Pass, host: Host) {
  return {
    onMessage(m: Msg | PopupMsg, sender: Sender, send: (r: unknown) => void): boolean {
      if (m && (m as PopupMsg).t === 'popup') {
        if (!isPopup(host, sender)) return false
        handlePopup(pass, host, m as PopupMsg).then(send, (e) => send({ ok: false, error: (e as Error).message } satisfies PopupReply))
        return true
      }
      const url = senderUrl(host, sender)
      if (!url || !m || typeof m.t !== 'string') return false
      const tab = sender.tab!.id!
      void host.store.set({ [skey(tab)]: url, [LAST]: tab })
      handle(pass, host.store, m as Msg, url, tab).then(send, (e) =>
        send({ ok: false, error: e instanceof Locked ? 'locked' : (e as Error).message } satisfies Reply))
      return true
    },
    /** A tab came to the front: it becomes the vault tab's fill target when we have seen its page. */
    async activated(tab: number) {
      if ((await host.store.get([skey(tab)]))[skey(tab)]) await host.store.set({ [LAST]: tab })
    },
    async tabClosed(tab: number) { await host.store.remove([pkey(tab), fkey(tab), skey(tab)]) },
  }
}
