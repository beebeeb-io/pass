// Service worker: auto-lock, and the broker for the content script. The popup owns the main wasm session; the
// master key sits in chrome.storage.session, so locking = removing it, and Pass.state() re-opens from it here.
import { chromeEnv, DEFAULT_GEN, Locked, Pass } from './pass.ts'
import { fillableUrl, hostOf, isNeverOffer } from './detect.ts'
import type { Msg, Reply } from './messages.ts'

chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === 'bb-pass-autolock') void chrome.storage.session.remove(['mk'])
})
chrome.runtime.onInstalled.addListener(() => void chrome.storage.session.remove(['mk']))

const pass = new Pass(chromeEnv())
const PENDING_TTL_MS = 120_000

interface Pending { at: number; url: string; username: string; password: string }
const pkey = (tab: number) => `pending:${tab}`

/** Never trust a URL from the page: use the tab URL the browser reports, top frame only. */
function senderUrl(s: chrome.runtime.MessageSender): string | undefined {
  if (s.id !== chrome.runtime.id || !s.tab || s.frameId !== 0) return undefined
  const u = s.tab.url ?? s.url
  return u && fillableUrl(u) ? u : undefined
}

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
  if (m.t === 'fill') return { ok: true, data: await pass.fillData(m.vaultId, m.id, url) }
  if (m.t === 'submitted') {
    if ((await pass.state()) !== 'unlocked' || !m.password) return { ok: true }
    const d = await pass.saveDecision(url, m.username, m.password)
    if (d.kind === 'none') return { ok: true }
    const p: Pending = { at: Date.now(), url: new URL(url).origin, username: m.username, password: m.password }
    await chrome.storage.session.set({ [pkey(tab)]: p })
    return { ok: true, offer: d.kind === 'new' ? { kind: 'new', username: m.username } : { kind: 'update', title: d.title, username: m.username } }
  }
  if (m.t === 'pending') {
    const p = (await chrome.storage.session.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
    if (!p || Date.now() - p.at > PENDING_TTL_MS || new URL(url).origin !== p.url || (await pass.state()) !== 'unlocked') return { ok: true }
    const d = await pass.saveDecision(url, p.username, p.password)
    if (d.kind === 'none') return { ok: true }
    return { ok: true, offer: d.kind === 'new' ? { kind: 'new', username: p.username } : { kind: 'update', title: d.title, username: p.username } }
  }
  if (m.t === 'dismiss') {
    await chrome.storage.session.remove([pkey(tab)])
    return { ok: true }
  }
  if (m.t === 'save') {
    const p = (await chrome.storage.session.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
    if (!p || new URL(url).origin !== p.url) throw new Error('nothing to save')
    const d = await pass.saveDecision(url, p.username, p.password)
    if (d.kind === 'new') await pass.saveLogin(url, p.username, p.password)
    else if (d.kind === 'update') await pass.updatePassword(url, d.vaultId, d.itemId, p.password)
    await chrome.storage.session.remove([pkey(tab)])
    return { ok: true }
  }
  return { ok: false, error: 'unknown message' }
}

chrome.runtime.onMessage.addListener((m: Msg, sender, send) => {
  const url = senderUrl(sender)
  if (!url || !m || typeof m.t !== 'string') return false
  handle(m, url, sender.tab!.id!).then(send, (e) =>
    send({ ok: false, error: e instanceof Locked ? 'locked' : (e as Error).message } satisfies Reply))
  return true
})
chrome.tabs.onRemoved.addListener((id) => void chrome.storage.session.remove([pkey(id)]))
