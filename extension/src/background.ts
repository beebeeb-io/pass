// Service worker: owns the one Pass session (wasm, in memory only), auto-lock, and the broker for the popup and
// the content script. Locking or stopping the worker drops the session; nothing secret is persisted.
import { chromeEnv, DEFAULT_GEN, KEEPALIVE_ALARM, Locked, LOCK_ALARM, loginCreds, Pass } from './pass.ts'
import { fillableUrl, hostOf, isNeverOffer, urlMatches } from './detect.ts'
import { POPUP_OPS } from './messages.ts'
import type { Msg, Offer, PopupMsg, PopupReply, Reply } from './messages.ts'

const pass = new Pass(chromeEnv())

chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === LOCK_ALARM) void pass.lock()
  else if (a.name === KEEPALIVE_ALARM) void pass.state() // the wake-up itself keeps the worker alive
})
chrome.runtime.onInstalled.addListener(() => void pass.lock())
const PENDING_TTL_MS = 120_000

/** `addTo`: the login was filled from another site via "Search all items"; saving means adding this site to it. */
interface Pending { at: number; url: string; username: string; password: string; addTo?: { vaultId: string; id: string } }
interface FilledFrom { at: number; url: string; vaultId: string; id: string }
const fkey = (tab: number) => `filled:${tab}`
const pkey = (tab: number) => `pending:${tab}`

/** Never trust a URL from the page: use the tab URL the browser reports, top frame only. */
function senderUrl(s: chrome.runtime.MessageSender): string | undefined {
  if (s.id !== chrome.runtime.id || !s.tab || s.frameId !== 0) return undefined
  const u = s.tab.url ?? s.url
  return u && fillableUrl(u) ? u : undefined
}

const addOffer = (p: Pending, title: string): Offer => ({ kind: 'addurl', username: p.username, title, host: hostOf(p.url) })

async function handle(m: Msg, url: string, tab: number): Promise<Reply> {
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
  if (m.t === 'all') {
    if ((await pass.state()) !== 'unlocked') return { ok: true, state: await pass.state() }
    const items = (await pass.allLogins()).map((x) => ({
      vaultId: x.vaultId, id: x.row.id, title: x.row.item.title,
      sub: x.row.item.fields.find((f) => f.kind !== 'hidden' && /user|e-?mail/i.test(f.name))?.value ?? '',
      hosts: x.row.item.urls.join(' '),
    }))
    return { ok: true, state: 'unlocked', items }
  }
  if (m.t === 'fill' && m.any) {
    // The user picked a login from the whole vault. Remember it when its saved sites do not cover this page.
    const hit = await pass.findLogin(m.vaultId, m.id)
    if (!hit) throw new Error('that login no longer exists')
    if (!hit.row.item.urls.some((u) => urlMatches(u, url))) {
      await chrome.storage.session.set({ [fkey(tab)]: { at: Date.now(), url: new URL(url).origin, vaultId: m.vaultId, id: m.id } satisfies FilledFrom })
    }
    return { ok: true, data: loginCreds(hit.row.item) }
  }
  if (m.t === 'fill') return { ok: true, data: await pass.fillData(m.vaultId, m.id, url) }
  if (m.t === 'submitted') {
    if ((await pass.state()) !== 'unlocked' || !m.password) return { ok: true }
    const from = (await chrome.storage.session.get([fkey(tab)]))[fkey(tab)] as FilledFrom | undefined
    if (from && Date.now() - from.at < PENDING_TTL_MS && from.url === new URL(url).origin) {
      const hit = await pass.findLogin(from.vaultId, from.id)
      // Only when the form was sent with that item's own password (the user did not type something else).
      if (hit && loginCreds(hit.row.item).password === m.password) {
        const p: Pending = { at: Date.now(), url: from.url, username: m.username, password: m.password, addTo: { vaultId: from.vaultId, id: from.id } }
        await chrome.storage.session.set({ [pkey(tab)]: p })
        return { ok: true, offer: addOffer(p, hit.row.item.title) }
      }
    }
    const d = await pass.saveDecision(url, m.username, m.password)
    if (d.kind === 'none') return { ok: true }
    const p: Pending = { at: Date.now(), url: new URL(url).origin, username: m.username, password: m.password }
    await chrome.storage.session.set({ [pkey(tab)]: p })
    return { ok: true, offer: d.kind === 'new' ? { kind: 'new', username: m.username } : { kind: 'update', title: d.title, username: m.username } }
  }
  if (m.t === 'pending') {
    const p = (await chrome.storage.session.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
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
    await chrome.storage.session.remove([pkey(tab), fkey(tab)])
    return { ok: true }
  }
  if (m.t === 'save') {
    const p = (await chrome.storage.session.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
    if (!p || new URL(url).origin !== p.url) throw new Error('nothing to save')
    if (p.addTo) {
      await pass.addSiteTo(url, p.addTo.vaultId, p.addTo.id)
      await chrome.storage.session.remove([pkey(tab), fkey(tab)])
      return { ok: true }
    }
    const d = await pass.saveDecision(url, p.username, p.password)
    if (d.kind === 'new') await pass.saveLogin(url, p.username, p.password)
    else if (d.kind === 'update') await pass.updatePassword(url, d.vaultId, d.itemId, p.password)
    await chrome.storage.session.remove([pkey(tab)])
    return { ok: true }
  }
  return { ok: false, error: 'unknown message' }
}

// An extension page: the popup, or vault.html (which opens in a browser tab, so a tab on the sender is fine). A content
// script's sender.url is the web page, never one of these two extension URLs.
const isPopup = (s: chrome.runtime.MessageSender) =>
  s.id === chrome.runtime.id && !!s.url && (s.url.startsWith(chrome.runtime.getURL('popup.html')) || s.url.startsWith(chrome.runtime.getURL('vault.html')))

async function handlePopup(m: PopupMsg): Promise<PopupReply> {
  if (!POPUP_OPS.includes(m.op)) return { ok: false, error: 'unknown message' }
  const args = Array.isArray(m.args) ? m.args : []
  return { ok: true, value: await (pass as any)[m.op](...args) }
}

chrome.runtime.onMessage.addListener((m: Msg | PopupMsg, sender, send) => {
  if (m && (m as PopupMsg).t === 'popup') {
    if (!isPopup(sender)) return false
    handlePopup(m as PopupMsg).then(send, (e) => send({ ok: false, error: (e as Error).message } satisfies PopupReply))
    return true
  }
  const url = senderUrl(sender)
  if (!url || !m || typeof m.t !== 'string') return false
  handle(m as Msg, url, sender.tab!.id!).then(send, (e) =>
    send({ ok: false, error: e instanceof Locked ? 'locked' : (e as Error).message } satisfies Reply))
  return true
})
chrome.tabs.onRemoved.addListener((id) => void chrome.storage.session.remove([pkey(id), fkey(id)]))
