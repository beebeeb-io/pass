// The broker between the service worker's one Pass session and its two kinds of callers. Kept free of chrome.* globals
// (everything comes in through `Host`) so the sender rules can be tested with plain objects.
import { IMMEDIATE_LOCK_MIN } from '../../ui/src/pass/types.ts'
import { DEFAULT_GEN, Locked, decideSave, loginCreds } from '../../ui/src/pass.ts'
import type { ErasedItem, Item, KV, LoginMatch, Pass } from '../../ui/src/pass.ts'
import { createQueue, firstCode, isKeyEntry, ownFirst, ownVault, setBackgroundRunner, setSlotRunner } from '../../ui/src/pass/items.ts'
import { onVaultChanged } from '../../ui/src/pass/live.ts'
import { normAutofill as normSettingsAutofill } from '../../ui/src/pass/settings.ts'
import { rankBy } from '../../ui/src/pass/search.ts'
import { fillableUrl, hostOf, isNeverOffer } from '../../ui/src/detect.ts'
import { siteFit, usageKey } from '../../ui/src/list.ts'
import { DESKTOP_OPS, PARTS_GONE, PART_ARG, PART_OPS, PICK_OPS, POPUP_OPS } from './messages.ts'
import { createParts, pageOf } from './parts.ts'
import type { Parts } from './parts.ts'
import { INLINE_KINDS, KIND_MSGS, cardValues, digitsOf, hasTotp, live, luhn } from './detect.ts'
import type { Autofill, CardOffer, FillKind, KindItem, KindMsg, KindReply } from './detect.ts'
import type { DesktopOps } from './desktop-pair.ts'
import type { FrameEvent, FrameOpen, Msg, Offer, PartRef, PickTarget, PopupMsg, PopupReply, Reply } from './messages.ts'
import { PLAN_ENDED, canSave, planOf } from './plan.ts'

/** The parts of chrome.runtime.MessageSender the rules look at. */
export interface Sender { id?: string; url?: string; frameId?: number; documentId?: string; tab?: { id?: number; url?: string } }
export interface Host {
  extId: string
  /** Absolute URL of a file in the extension. */
  pageUrl(path: string): string
  store: KV
  /** The persistent shared settings (chrome.storage.local, the KV Settings writes to): the `autofill` key lives here, not in `store`. */
  settings: KV
  /** The active tab of the browser window the user is looking at, when it is a web page we may fill. */
  activeWebTab(): Promise<{ tab: number; url: string } | undefined>
  /** Message one tab's content script. Resolves to its reply. */
  sendToTab(tab: number, msg: unknown): Promise<{ ok: boolean; error?: string } | undefined>
  /** Put text on the clipboard from where the browser allows it (Firefox: the background page, with clipboardWrite) and clear it
   *  later. `keep`: do not clear it after 30 s (the text stands nowhere else). Absent or false where only the content script can
   *  (Chrome's service worker has no clipboard). */
  copyText?(text: string, keep?: boolean): Promise<boolean>
  /** Open the plans page of the account in a new tab. */
  openPlans?(): void
}
export const PENDING_TTL_MS = 120_000
/** The health report (a sync, a hash and a breach lookup of every password: minutes on a big vault, in one wasm call nothing can get in front of)
 *  starts only after the broker has had no user request for this long; a card or a fill during the wait goes first. */
export const HEALTH_QUIET_MS = 10_000
/** Read-only polls the vault tab's watchers make on a timer (shell watch/status, lock screen banner): never count as user activity. */
const PASSIVE_OPS = new Set<string>(['state', 'online', 'lastSynced', 'emergencyList', 'touch', 'lockInfo', 'emptyOldTrash', 'plan', 'hasCopy'])

/** `addTo`: the login was filled from another site via "Search all items"; saving means adding this site to it. */
interface Pending { at: number; url: string; username: string; password: string; addTo?: { vaultId: string; id: string }; refused?: true }
interface FilledFrom { at: number; url: string; vaultId: string; id: string }
const fkey = (tab: number) => `filled:${tab}`
const pkey = (tab: number) => `pending:${tab}`
const ckey = (tab: number) => `pendingcard:${tab}`
// The password the inline generator made for this tab, per origin. Session storage only (cleared on lock), never a hash on disk.
interface Generated { at: number; origin: string; password: string }
const gkey = (tab: number) => `generated:${tab}`
// The user name a step-1 page (no password yet) sent, kept for the password step of the same tab and origin.
interface UserHint { at: number; origin: string; username: string }
const ukey = (tab: number) => `userhint:${tab}`

// A pending entry is a plaintext password or card (with CVC) waiting for the save prompt: it must not outlive the
// unlocked session. chrome.storage.session cannot list keys through `KV`, so the tabs that hold one are indexed here.
const PTABS = 'pendingTabs'
let indexQ: Promise<unknown> = Promise.resolve()
function setPending(store: KV, tab: number, key: string, value: unknown): Promise<void> {
  const run = indexQ.then(async () => {
    const tabs = ((await store.get([PTABS]))[PTABS] as number[] | undefined) ?? []
    await store.set({ [key]: value, [PTABS]: tabs.includes(tab) ? tabs : [...tabs, tab] })
  })
  indexQ = run.catch(() => {})
  return run
}
/** Drops every tab's pending login and card. */
export function clearPending(store: KV): Promise<void> {
  const run = indexQ.then(async () => {
    const tabs = ((await store.get([PTABS]))[PTABS] as number[] | undefined) ?? []
    await store.remove([...tabs.flatMap((t) => [pkey(t), ckey(t), gkey(t), ukey(t)]), PTABS])
  })
  indexQ = run.catch(() => {})
  return run
}

/** The in-page frame (inpage.html) sits in a sub-frame of the tab; its own sender.url is the extension's, never the page's. */
export function isInpageFrame(host: Host, s: Sender): boolean {
  if (s.id !== host.extId || !s.tab || s.frameId === 0 || !s.url) return false
  // With use_dynamic_url the frame's address carries a per-session id, not the one pageUrl() gives: the scheme and the path decide (sender.id is already ours).
  try { const u = new URL(s.url); return (u.protocol === 'chrome-extension:' || u.protocol === 'moz-extension:') && u.pathname === '/inpage.html' } catch { return false }
}
/** Never trust a URL from the page: use the tab URL the browser reports. The sender is the tab's top frame (content script) or the extension's own in-page frame. */
function senderUrl(host: Host, s: Sender): string | undefined {
  if (s.id !== host.extId || !s.tab || !(s.frameId === 0 || isInpageFrame(host, s))) return undefined
  const u = s.tab.url // not s.url: for the frame that is the extension's own address
  return u && fillableUrl(u) ? u : undefined
}
/** Asks only the frame may make: the PIN typed there, the search over every login, a login saved for another site. */
const FRAME_ASKS = ['framePin', 'searchAll', 'fillOther', 'frameCopy', 'openPlans']
const okey = (tab: number) => `frame:${tab}`


const AUTOFILL_KEY = 'autofill'
/** Autofill switches from the shared settings (KV key `autofill` = { enabled, offerSave, never }, written by Settings).
 *  `enabled` gates every kind of fill; `offerSave` gates the save prompts. Missing or malformed → everything on. */
export async function readAutofill(settings: KV): Promise<Autofill> {
  const a = normSettingsAutofill((await settings.get([AUTOFILL_KEY]))[AUTOFILL_KEY])
  return { logins: a.enabled, cards: false, identities: false, totp: a.enabled && a.suggestOtp !== false, savePrompt: a.offerSave, fillOnClick: a.fillOnClick !== false, offerUpdate: a.offerUpdate !== false }
}
/** Whether a desktop app is paired with this browser: read from the record the browser keeps, without asking the app. */
async function desktopPaired(settings: KV): Promise<boolean> {
  try { return !!(await settings.get(['desktop_pair']))['desktop_pair'] } catch { return false }
}
/** What may be offered for filling or saving: never a trashed or archived item, and never the "Beebeeb Pass" entry. The pass
 *  layer leaves the entry out too; this is the worker's own check, whatever a page asks for. */
const offerable = (item: Item): boolean => live(item) && !isKeyEntry(item)
/** Logins for this page that may be offered. */
async function liveMatches(pass: Pass, url: string, otp = false): Promise<LoginMatch[]> {
  return (await pass.matches(url, otp)).filter((x) => offerable(x.row.item))
}
/** A login by id (a pick, or a save waiting on it). The entry has no login here, even when its id is sent. */
async function findOffered(pass: Pass, vaultId: string, itemId: string): Promise<LoginMatch | undefined> {
  const hit = await pass.findLogin(vaultId, itemId)
  return hit && !isKeyEntry(hit.row.item) ? hit : undefined
}
/** A card in the item model. The v2 lists start empty; `createItem` keeps type, title, fields and urls. */
export function newCard(number: string, name: string, exp: string, csc: string): Item {
  const now = Date.now(), d = digitsOf(number)
  return { v: 2, type: 'card', title: `Card ending ${d.slice(-4)}`, urls: [], notes: '', created: now, updated: now, tags: [], favorite: false, sections: [],
    fields: [{ id: 'holder', name: 'Cardholder', kind: 'text', value: name }, { id: 'brand', name: 'Brand', kind: 'text', value: '' },
      { id: 'number', name: 'Number', kind: 'hidden', value: d }, { id: 'expiry', name: 'Expiry', kind: 'text', value: exp }, { id: 'cvc', name: 'CVC', kind: 'hidden', value: csc }] }
}
/** What is saved without a vault picked goes into the first vault of this person. */
async function firstVault(pass: Pass): Promise<string> {
  const v = ownVault(await pass.vaults())
  if (!v) throw new Error('no vault to save into')
  return v.id
}

/** A new login into the vault the user picked in the card (the first vault when none). */
async function saveNewLogin(pass: Pass, url: string, username: string, password: string, vaultId?: string): Promise<void> {
  if (!vaultId) return pass.saveLogin(url, username, password)
  if (!(await pass.vaults()).some((v) => v.id === vaultId && v.role !== 'viewer')) throw new Error('that vault cannot take a login')
  const now = Date.now()
  await pass.createItem(vaultId, {
    type: 'login', title: hostOf(url).replace(/^www\./, ''), urls: [new URL(url).origin], notes: '', created: now, updated: now,
    fields: [{ id: 'username', name: 'Username', kind: 'text', value: username }, { id: 'password', name: 'Password', kind: 'hidden', value: password }],
  } as Item)
}

const addOffer = (p: Pending, title: string): Offer => ({ kind: 'addurl', username: p.username, title, host: hostOf(p.url) })

/** Work that runs after the reply is sent, outside the fill's critical path. */
type Defer = (f: () => Promise<unknown>) => void
const RECORD_TIMEOUT_MS = 10_000
const RECORD_QUIET_MS = 1_500

async function handle(pass: Pass, store: KV, settings: KV, m: Msg, url: string, tab: number, defer: Defer = (f) => void f().catch(() => {})): Promise<Reply> {
  const af = await readAutofill(settings)
  const never = await pass.neverOfferList()
  if (m.t === 'never') {
    await pass.setNeverOffer(hostOf(url), m.on)
    return { ok: true }
  }
  if (isNeverOffer(never, url)) return { ok: true, never: true }
  if (m.t === 'generate') {
    const password = await pass.generate(DEFAULT_GEN)
    const keep = tab >= 0 && af.savePrompt && (await canSave(pass))
    if (keep) await setPending(store, tab, gkey(tab), { at: Date.now(), origin: new URL(url).origin, password } satisfies Generated)
    return { ok: true, password, ...(keep ? {} : { unsaved: true }) }
  }
  // Frame-only asks (the broker refuses them from anywhere else): the PIN typed in the frame, the search over the whole vault, a pick of a login saved for another site.
  const fm = m as unknown as { t: string; pin?: string; q?: string; vaultId?: string; id?: string; at?: number; remember?: boolean; asNew?: boolean; full?: boolean }
  if (fm.t === 'framePin') {
    try { await pass.unlockWithPin(String(fm.pin ?? '')); return { ok: true } } catch (err) {
      const left = (err as { attemptsLeft?: unknown }).attemptsLeft
      return { ok: false, error: (err as Error).message, ...(typeof left === 'number' ? { attemptsLeft: left } : {}) } as Reply
    }
  }
  if (fm.t === 'searchAll') {
    if (!af.logins || !af.fillOnClick) return { ok: true, items: [] }
    if ((await pass.state()) !== 'unlocked') return { ok: true, state: await pass.state() }
    const q = String(fm.q ?? '').trim().toLowerCase().slice(0, 100)
    const here = new Set((await liveMatches(pass, url)).map((x) => `${x.vaultId}/${x.row.id}`))
    const hostsOf = (it: Item) => it.urls.map((u) => { try { return hostOf(u) } catch { return '' } }).filter(Boolean)
    const items = rankBy((await pass.allLogins()).filter((x) => offerable(x.row.item)), (x) => x.row.item, q)
      .slice(0, 30)
      .map((x) => ({ vaultId: x.vaultId, id: x.row.id, title: x.row.item.title, sub: loginCreds(x.row.item).username, hosts: hostsOf(x.row.item)[0] ?? '', other: !here.has(`${x.vaultId}/${x.row.id}`) }))
    return { ok: true, state: 'unlocked', items }
  }
  if (fm.t === 'fillOther') {
    // A login saved for another site, picked after the frame asked the user. With `remember` this site is added to it; without, the next save offers to.
    if (!af.logins || !af.fillOnClick) return { ok: false, error: 'off' }
    const hit = typeof fm.vaultId === 'string' && typeof fm.id === 'string' ? await findOffered(pass, fm.vaultId, fm.id) : undefined
    if (!hit || !offerable(hit.row.item)) throw new Error('that login no longer exists')
    let remembered = false
    if (!(await liveMatches(pass, url)).some((x) => x.vaultId === hit.vaultId && x.row.id === hit.row.id)) {
      if (fm.remember) { try { await pass.addSiteTo(url, hit.vaultId, hit.row.id); remembered = true } catch { /* the fill still happens */ } }
      else await store.set({ [fkey(tab)]: { at: Date.now(), url: new URL(url).origin, vaultId: hit.vaultId, id: hit.row.id } satisfies FilledFrom })
    }
    defer(() => pass.recordUse(hit.vaultId, hit.row.id, usageKey(hit.row.item, url), Date.now()))
    return { ok: true, data: loginCreds(hit.row.item), ...(fm.remember ? { remembered } : {}) } as Reply
  }
  if (m.t === 'list') {
    if (!af.logins || !af.fillOnClick) return { ok: true, off: true } as Reply
    const st = await pass.state()
    if (st !== 'unlocked') return { ok: true, state: st, host: hostOf(url), pin: await pass.lockInfo().then((i) => !!i.pin, () => false), desktop: await desktopPaired(settings) } as Reply
    const items = (await liveMatches(pass, url)).map((x) => ({
      vaultId: x.vaultId, id: x.row.id, title: x.row.item.title,
      sub: loginCreds(x.row.item).username,
      ...(x.site ? { hosts: x.site } : {}), // saved for another address of this site: the card says which
    }))
    return { ok: true, state: 'unlocked', items, host: hostOf(url), ...(await canSave(pass) ? {} : { readOnly: true }) } as Reply
  }
  if (m.t === 'fill') {
    if (!af.logins || !af.fillOnClick) return { ok: false, error: 'off' }
    // Re-check the site match here: a compromised page cannot ask for another site's login.
    const hit = (await liveMatches(pass, url)).find((x) => x.vaultId === m.vaultId && x.row.id === m.id)
    if (!hit) throw new Error('no matching login for this site')
    // Queued after the reply (the broker runs it in the same serial queue, so it never overlaps another wasm call, with a timeout).
    defer(() => pass.recordUse(hit.vaultId, hit.row.id, usageKey(hit.row.item, url), Date.now()))
    return { ok: true, data: loginCreds(hit.row.item) }
  }
  if ((m.t === 'submitted' || m.t === 'pending') && !af.savePrompt) return { ok: true }
  if (m.t === 'submitted') {
    if (!(await canSave(pass))) {
      // Pass made this password and said it would offer to save it: say that it can't, with the password to copy.
      if (!m.password || tab < 0 || (await pass.state()) !== 'unlocked') return { ok: true }
      const here = new URL(url).origin
      const g = await store.get([gkey(tab), ukey(tab)])
      const made = g[gkey(tab)] as Generated | undefined
      if (!made || made.origin !== here || made.password !== m.password) return { ok: true }
      const hint = g[ukey(tab)] as UserHint | undefined
      const username = m.username || (hint?.origin === here ? hint.username : '')
      await setPending(store, tab, pkey(tab), { at: Date.now(), url: here, username, password: m.password, refused: true } satisfies Pending)
      return { ok: true, offer: { kind: 'refused', username, host: hostOf(url) } as Offer }
    }
    const origin = new URL(url).origin
    // A step-1 page (user name, no password yet): keep the name for the password step.
    if (!m.password) {
      if (m.username && tab >= 0) await setPending(store, tab, ukey(tab), { at: Date.now(), origin, username: m.username } satisfies UserHint)
      return { ok: true }
    }
    const got = await store.get([fkey(tab), pkey(tab), gkey(tab), ukey(tab)])
    const from = got[fkey(tab)] as FilledFrom | undefined
    // A generated password ends as ONE login: a repeat submit of it (the click and the form submit, or a step that lost the
    // user name) replaces the pending entry, and keeps the user name the earlier submit had.
    const gen = got[gkey(tab)] as Generated | undefined
    if (gen && gen.origin === origin && gen.password === m.password && Date.now() - gen.at < PENDING_TTL_MS) {
      const prev = got[pkey(tab)] as Pending | undefined
      if (!m.username && prev && prev.url === origin && prev.password === m.password && !prev.addTo) m.username = prev.username
    }
    if (!m.username) {
      const hint = got[ukey(tab)] as UserHint | undefined
      if (hint && hint.origin === origin && Date.now() - hint.at < PENDING_TTL_MS) m.username = hint.username
    }
    if (from && Date.now() - from.at < PENDING_TTL_MS && from.url === new URL(url).origin) {
      const hit = await findOffered(pass, from.vaultId, from.id)
      // Only when the form was sent with that item's own password (the user did not type something else), and never for a login of this site.
      if (hit && !siteFit(hit.row.item, url) && loginCreds(hit.row.item).password === m.password) {
        const p: Pending = { at: Date.now(), url: from.url, username: m.username, password: m.password, addTo: { vaultId: from.vaultId, id: from.id } }
        await setPending(store, tab, pkey(tab), p)
        return { ok: true, offer: addOffer(p, hit.row.item.title) }
      }
    }
    const d = decideSave(await liveMatches(pass, url), m.username, m.password)
    if (d.kind === 'none') return { ok: true }
    const p: Pending = { at: Date.now(), url: new URL(url).origin, username: m.username, password: m.password }
    await setPending(store, tab, pkey(tab), p)
    if (d.kind === 'update' && !af.offerUpdate) return { ok: true }
    return { ok: true, offer: d.kind === 'new' ? { kind: 'new', username: m.username, host: hostOf(url) } : { kind: 'update', title: d.title, username: m.username, host: hostOf(url), ...(d.savedFor ? { savedFor: d.savedFor } : {}) } }
  }
  if (m.t === 'pending') {
    const p = (await store.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
    if (!p || Date.now() - p.at > PENDING_TTL_MS || new URL(url).origin !== p.url || (await pass.state()) !== 'unlocked') return { ok: true }
    const can = await canSave(pass)
    if (!can) {
      const made = (await store.get([gkey(tab)]))[gkey(tab)] as Generated | undefined
      if (!p.refused && !(made && made.origin === p.url && made.password === p.password)) return { ok: true }
      return { ok: true, offer: { kind: 'refused', username: p.username, host: hostOf(url), ...(fm.full ? { password: p.password } : {}) } as Offer }
    }
    if (p.addTo) {
      const hit = await findOffered(pass, p.addTo.vaultId, p.addTo.id)
      return hit && !siteFit(hit.row.item, url) ? { ok: true, offer: addOffer(p, hit.row.item.title) } : { ok: true }
    }
    const all = await liveMatches(pass, url)
    const d = decideSave(all, p.username, p.password)
    if (d.kind === 'none') return { ok: true }
    if (d.kind === 'update' && !af.offerUpdate) return { ok: true }
    const offer: Offer = d.kind === 'new' ? { kind: 'new', username: p.username, host: hostOf(url) } : { kind: 'update', title: d.title, username: p.username, host: hostOf(url), ...(d.savedFor ? { savedFor: d.savedFor } : {}) }
    // The frame (an extension page) draws the password readable, before and after, and the vault picker; the content script never asks for it.
    if (fm.full) {
      const before = d.kind === 'update' ? all.find((x) => x.vaultId === d.vaultId && x.row.id === d.itemId) : undefined
      const vaults = ownFirst((await pass.vaults()).filter((v) => v.role !== 'viewer')).map((v) => ({ id: v.id, name: v.name, ...(v.role === 'owner' ? {} : { shared: true }) }))
      Object.assign(offer, { password: p.password, vaults, ...(before ? { before: loginCreds(before.row.item).password } : {}) })
    }
    return { ok: true, offer }
  }
  if (m.t === 'dismiss') {
    await store.remove([pkey(tab), fkey(tab), ckey(tab), gkey(tab), ukey(tab)])
    return { ok: true }
  }
  if (m.t === 'save') {
    const p = (await store.get([pkey(tab)]))[pkey(tab)] as Pending | undefined
    if (!p || new URL(url).origin !== p.url) throw new Error('nothing to save')
    try {
      if (p.addTo) {
        if (!(await findOffered(pass, p.addTo.vaultId, p.addTo.id))) throw new Error('that login no longer exists')
        await pass.addSiteTo(url, p.addTo.vaultId, p.addTo.id)
        await store.remove([pkey(tab), fkey(tab)])
        return { ok: true }
      }
      const d = decideSave(await liveMatches(pass, url), p.username, p.password)
      // saveLogin writes a plain login (a v1 shape reads as v2 with defaults); updatePassword spreads the stored item, so
      // tags, sections, passkeys and attachments stay. Neither goes through the popup's prepareItem, which drops them.
      if (d.kind === 'new' || fm.asNew) await saveNewLogin(pass, url, p.username, p.password, fm.vaultId)
      else if (d.kind === 'update') await pass.updatePassword(url, d.vaultId, d.itemId, p.password)
      await store.remove([pkey(tab), gkey(tab), ukey(tab)])
      return { ok: true }
    } catch (e) {
      if ((await pass.state()) !== 'unlocked' || (await planOf(pass)) === 'full') throw e
      // The plan ended: the login stays as the card that says it is not saved, and the password can be copied from there.
      if (p.addTo) await store.remove([pkey(tab), fkey(tab)])
      else await setPending(store, tab, pkey(tab), { ...p, at: Date.now(), refused: true })
      return { ok: false, error: PLAN_ENDED }
    }
  }
  return { ok: false, error: 'unknown message' }
}


// ---- cards, identities, one-time codes ----
interface PendingCard { at: number; origin: string; number: string; name: string; exp: string; csc: string }
const KIND_SETTING: Record<FillKind, keyof Autofill> = { card: 'cards', identity: 'identities', totp: 'totp' }

/** One-time codes of logins for this site only; cards and identities are never listed inline. */
async function listKind(pass: Pass, _kind: FillKind, url: string, withCode: boolean): Promise<Array<KindItem & { code?: string; period?: number }>> {
  const rows = (await liveMatches(pass, url, true)).filter((x) => hasTotp(x.row.item))
  // The live code goes to the extension's own frame only (it draws it); the page's content script gets the list without it, as fillKind does.
  return Promise.all(rows.map(async (x) => {
    const base = { vaultId: x.vaultId, id: x.row.id, title: x.row.item.title, sub: loginCreds(x.row.item).username }
    if (!withCode) return base
    try { const s = await pass.totp(firstCode(x.row.item)!); return { ...base, code: s.code, period: s.period } } catch { return base }
  }))
}

async function handleKind(pass: Pass, store: KV, settings: KV, m: KindMsg, url: string, tab: number, copyText?: Host['copyText'], fromFrame = false): Promise<KindReply> {
  const af = await readAutofill(settings)
  if (isNeverOffer(await pass.neverOfferList(), url)) return { ok: true, never: true }
  const state = await pass.state()
  if (m.t === 'listKind' || m.t === 'fillKind') {
    if (!INLINE_KINDS.includes(m.kind)) return { ok: false, error: 'not offered inline' }
    if (!af[KIND_SETTING[m.kind]]) return { ok: true, off: true }
    if (state !== 'unlocked') return m.t === 'fillKind' ? { ok: false, error: 'locked' } : { ok: true, state, pin: await pass.lockInfo().then((i) => !!i.pin, () => false), desktop: await desktopPaired(settings) } as KindReply
    if (m.t === 'listKind') return { ok: true, state: 'unlocked', items: await listKind(pass, m.kind, url, fromFrame) }
    if (typeof m.vaultId !== 'string' || typeof m.id !== 'string') return { ok: false, error: 'bad request' }
    const hit = (await liveMatches(pass, url, true)).find((x) => x.vaultId === m.vaultId && x.row.id === m.id)
    const secret = hit ? firstCode(hit.row.item) : undefined
    if (!secret) throw new Error('no matching login for this site')
    const code = (await pass.totp(secret)).code
    // `copy`: the login fill wants the code on the clipboard. Done here when the host can; else the content script writes it.
    const copied = (m as { copy?: boolean }).copy && copyText ? await copyText(code).catch(() => false) : false
    return { ok: true, values: { otp: code }, ...(copied ? { copied } : {}) } as KindReply
  }
  if (state !== 'unlocked' || !af.savePrompt) return m.t === 'saveCard' ? { ok: false, error: 'locked' } : { ok: true }
  if (m.t !== 'saveCard' && !(await canSave(pass))) return { ok: true }
  const cardOffer = async (p: PendingCard): Promise<CardOffer | undefined> => {
    // Same number already saved (in any vault, trashed or not): nothing to offer.
    const all = await pass.vaults()
    if (!ownVault(all)) return undefined // no own vault to keep it in
    for (const v of all) for (const r of await pass.items(v.id)) if (r.item.type === 'card' && cardValues(r.item)['cc-number'] === digitsOf(p.number)) return undefined
    return { kind: 'newcard', title: `Card ending ${digitsOf(p.number).slice(-4)}` }
  }
  if (m.t === 'submittedCard') {
    if (typeof m.number !== 'string' || !luhn(m.number)) return { ok: true }
    const p: PendingCard = { at: Date.now(), origin: new URL(url).origin, number: m.number, name: String(m.name ?? ''), exp: String(m.exp ?? ''), csc: String(m.csc ?? '') }
    const offer = await cardOffer(p)
    if (offer) await setPending(store, tab, ckey(tab), p)
    return { ok: true, offer }
  }
  const p = (await store.get([ckey(tab)]))[ckey(tab)] as PendingCard | undefined
  if (m.t === 'pendingCard') {
    if (!p || Date.now() - p.at > PENDING_TTL_MS || new URL(url).origin !== p.origin) return { ok: true }
    return { ok: true, offer: await cardOffer(p) }
  }
  if (m.t === 'saveCard') {
    if (!p || Date.now() - p.at > PENDING_TTL_MS || new URL(url).origin !== p.origin) throw new Error('nothing to save')
    try {
      await pass.createItem(await firstVault(pass), newCard(p.number, p.name, p.exp, p.csc))
      await store.remove([ckey(tab)])
      return { ok: true }
    } catch (e) {
      if ((await pass.state()) !== 'unlocked' || (await planOf(pass)) === 'full') throw e
      await store.remove([ckey(tab)])
      return { ok: false, error: PLAN_ENDED }
    }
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

async function handlePick(pass: Pass, host: Host, m: PopupMsg, defer: Defer): Promise<PopupReply> {
  // The popup closed or the vault tab was hidden: lock when the setting is "Immediately" and we are unlocked. Decided here, not in the page.
  if (m.op === 'leave') {
    if ((await pass.state()) === 'unlocked' && (await pass.autoLockMinutes()) === IMMEDIATE_LOCK_MIN) await pass.lock()
    return { ok: true, value: null }
  }
  const t = await pickTarget(host)
  if (m.op === 'pickTarget') return { ok: true, value: t ? ({ host: hostOf(t.url), url: t.url } satisfies PickTarget) : null }
  // fillPick(vaultId, itemId, host): `host` is what the user confirmed; the target must still be that site.
  const [vaultId, itemId, confirmed] = m.args
  if (typeof vaultId !== 'string' || typeof itemId !== 'string' || typeof confirmed !== 'string') return { ok: false, error: 'bad request' }
  if (!t || hostOf(t.url) !== confirmed) return { ok: false, error: 'The tab changed. Pick again.' }
  const hit = await findOffered(pass, vaultId, itemId)
  if (!hit) return { ok: false, error: 'that login no longer exists' }
  const c = loginCreds(hit.row.item)
  const r = await host.sendToTab(t.tab, { t: 'fillpick', origin: new URL(t.url).origin, username: c.username, password: c.password })
  if (!r?.ok) return { ok: false, error: r?.error ?? 'Open the sign-in form on that tab first.' }
  defer(() => pass.recordUse(vaultId, itemId, usageKey(hit.row.item, t.url), Date.now()))
  await host.store.set({ [fkey(t.tab)]: { at: Date.now(), url: new URL(t.url).origin, vaultId, id: itemId } satisfies FilledFrom })
  return { ok: true, value: null }
}

/** The health report is a sync plus a hash of every password: one per unlock is enough. It is kept for HEALTH_TTL_MS and dropped
 *  on lock, sign-out and any popup op that can change items, so the popup, the vault tab and a reopened popup never hammer the API. */
export const HEALTH_TTL_MS = 5 * 60_000
const CHANGES_ITEMS = /^(save|create|delete|move|import|restore|purge|emptyOld|attach|update|accept|forget|leave|remove|transfer)/
interface HealthCache { key: string; at: number; value: Promise<unknown> }
/** `n` goes up with every op that can change items; `from` is what it was when the check that runs now began. */
interface HealthKeep { c?: HealthCache; n: number; from?: number }
/** The one queue per Pass for every call into the worker's wasm session (broker messages and passkey store calls). */
const queues = new WeakMap<object, ReturnType<typeof createQueue>>()
export function workerQueue(pass: object): ReturnType<typeof createQueue> {
  let q = queues.get(pass)
  if (!q) queues.set(pass, (q = createQueue()))
  return q
}

async function handlePopup(pass: Pass, host: Host, m: PopupMsg, parts: Parts, page: string, desktop?: DesktopOps, hc?: HealthKeep, defer: Defer = (f) => void f().catch(() => {})): Promise<PopupReply> {
  if (hc) {
    if (m.op === 'healthReport') {
      const [ids, again] = Array.isArray(m.args) ? m.args : []
      const key = JSON.stringify(ids ?? [])
      if (again === true) hc.c = undefined // the person asked for a new check
      if ((await pass.state()) !== 'unlocked') hc.c = undefined // never serve a report while locked
      if (!hc.c || hc.c.key !== key || Date.now() - hc.c.at > HEALTH_TTL_MS) {
        const value = (pass as any).healthReport(ids, again === true)
        const entry = { key, at: Date.now(), value }
        hc.c = entry
        const from = (hc.from ??= hc.n) // an ask during a check gets that check's answer
        const over = (ok: boolean) => { hc.from = undefined; if ((!ok || hc.n !== from) && hc.c === entry) hc.c = undefined }
        value.then(() => over(true), () => over(false)) // a failure is never cached, nor what was read before a change
      }
      return { ok: true, value: await hc.c.value }
    }
    if (m.op === 'lock' || m.op === 'signOut' || CHANGES_ITEMS.test(m.op)) { hc.c = undefined; hc.n++ }
  }
  if ((DESKTOP_OPS as readonly string[]).includes(m.op)) {
    if (!desktop) return { ok: false, error: 'unknown message' }
    const args = Array.isArray(m.args) ? m.args : []
    return { ok: true, value: await (desktop as any)[m.op](...args) }
  }
  if ((PICK_OPS as readonly string[]).includes(m.op)) return handlePick(pass, host, m, defer)
  if (!(POPUP_OPS as readonly string[]).includes(m.op)) return { ok: false, error: 'unknown message' }
  const args = Array.isArray(m.args) ? m.args : []
  // The PRF output crosses messaging as base64 (remote.ts toB64); the worker's Pass wants bytes.
  const bytesAt = m.op === 'passkeyEnrollFinish' ? 1 : m.op === 'passkeyUnlockFinish' ? 0 : -1
  if (bytesAt >= 0) {
    const v = args[bytesAt]
    if (typeof v !== 'string') return { ok: false, error: 'expected base64 bytes' }
    args[bytesAt] = Uint8Array.from(atob(v), (c) => c.charCodeAt(0))
  }
  const locks = parts.locks()
  const value = await (pass as any)[m.op](...args)
  // Asked on a timer, so only the vaults that lost something are pulled again, and not with vaults(): that counts as activity.
  if (m.op === 'emptyOldTrash') for (const id of new Set((value as ErasedItem[]).map((e) => e.vaultId))) defer(() => pass.items(id))
  // Bytes back cross as base64 too (an attached file, an export): without structured-clone messaging Chrome turns a
  // Uint8Array into a plain object, which remote.ts cannot read. Big ones cross in parts.
  if (!(value instanceof Uint8Array)) return { ok: true, value }
  if (parts.locks() !== locks) { value.fill(0); throw new Locked() }
  return parts.give(value, page)
}

/** An error for the page: its text (which carries the codes), and the fields a message would otherwise lose. */
function errorReply(e: unknown): PopupReply {
  const x = (e && typeof e === 'object' ? e : {}) as { message?: unknown; attemptsLeft?: unknown; code?: unknown }
  return { ok: false, error: typeof x.message === 'string' ? x.message : String(e),
    ...(typeof x.attemptsLeft === 'number' ? { attemptsLeft: x.attemptsLeft } : {}), ...(typeof x.code === 'string' ? { code: x.code } : {}) }
}

/** These run beside the queue: only their first step takes a slot (setSlotRunner), the network does not. */
const BESIDE = new Set(['attachUpload', 'attachDownload', 'healthReport'])

/** The one onMessage handler. Returns true when it will answer asynchronously (chrome's contract). */
export function createBroker(pass: Pass, host: Host, desktop?: DesktopOps, opts: { healthQuietMs?: number } = {}) {
  const parts = createParts()
  // Lock and sign-out (popup, vault tab, auto-lock alarm: all go through pass.lock / pass.signOut) drop the pending
  // plaintext. A new worker starts locked, so what an earlier one left in session storage goes too.
  for (const op of ['lock', 'signOut'] as const) {
    const raw = pass[op].bind(pass)
    pass[op] = async () => { parts.clear(); try { await raw() } finally { parts.clear(); await clearPending(host.store) } }
  }
  const hc: HealthKeep = { n: 0 }
  // Runs deferred work after a reply, one at a time in the wasm queue; a stalled call is abandoned after RECORD_TIMEOUT_MS.
  const deferTo = (todo: Array<() => Promise<unknown>>) => (f: () => Promise<unknown>) => void todo.push(f)
  const flush = (todo: Array<() => Promise<unknown>>, whenQuietMs = 0) => {
    if (whenQuietMs && todo.length) return void idle(whenQuietMs).then(() => flush(todo))
    for (const f of todo) void serial(() => new Promise<void>((res) => {
      const t = setTimeout(res, RECORD_TIMEOUT_MS)
      f().catch(() => {}).finally(() => { clearTimeout(t); res() })
    })).catch(() => {})
  }
  // wasm-bindgen sessions throw "recursive use of an object" when two calls overlap. Each message runs alone, in arrival order;
  // an error does not stall the queue. (The Pass core queues its own mutating calls inside this one: never nested the other way.)
  const serial = workerQueue(pass)
  // The first step of a health report reads every vault in the one queue, so it never goes in front of a user's request: the check waits
  // until nothing user-driven (a card, a fill, a popup call) has run for a moment, and starts over when one comes in while it waits.
  const quietMs = opts.healthQuietMs ?? HEALTH_QUIET_MS
  let busy = 0, lastUser = 0
  const user = <T>(p: Promise<T>): Promise<T> => { busy++; lastUser = Date.now(); return p.finally(() => { busy--; lastUser = Date.now() }) }
  const idle = async (ms: number) => { while (busy > 0 || Date.now() - lastUser < ms) await new Promise((r) => setTimeout(r, Math.max(20, Math.min(100, ms)))) }
  const quiet = async () => { const arrived = Date.now(); while (busy > 0 || Date.now() - Math.max(lastUser, arrived) < quietMs) await new Promise((r) => setTimeout(r, Math.max(20, Math.min(100, quietMs)))) }
  // Background pulls (a refresh of the held lists) wait for a moment without a user request, then take one queue slot per step.
  setBackgroundRunner(async (f) => { await idle(quietMs && RECORD_QUIET_MS); return serial(f) })
  setSlotRunner(serial)
  // A live "vault changed": pull that vault (after that moment, one queue slot, coalesced), so the held lists are current when the next card opens.
  const changed = new Set<string>()
  onVaultChanged((id) => {
    if (changed.has(id)) return
    changed.add(id)
    void idle(quietMs && RECORD_QUIET_MS).then(() => serial(async () => { changed.delete(id); await pass.items(id) })).catch(() => {})
  })
  pass.onLock?.(() => { hc.c = undefined; parts.clear(); void clearPending(host.store).catch(() => {}) }) // any lock: user, auto-lock alarm, desktop app, sign-out
  void pass.state().then((s) => (s === 'unlocked' ? undefined : clearPending(host.store))).catch(() => {})
  return {
    onMessage(m: Msg | PopupMsg, sender: Sender, send: (r: unknown) => void): boolean {
      if (m && (m as PopupMsg).t === 'popup') {
        if (!isPopup(host, sender)) return false
        // Desktop-app ops wait on the native host (up to 60 s, or no timeout) and only read email/state: they stay out of the queue.
        // Lock, sign-out and leave must not wait behind a slow call (a sync, an import); lock drops the session under it.
        const op = (m as PopupMsg).op
        const page = pageOf(sender)
        const args = Array.isArray((m as PopupMsg).args) ? (m as PopupMsg).args : []
        if ((PART_OPS as readonly string[]).includes(op)) { send(parts.answer(op, args, page)); return true }
        // File bytes sent before in parts are taken here, before the call waits its turn: a long queue must not outlast them.
        const n = PART_ARG[op]
        const ref = n === undefined ? undefined : args[n]
        let file: Uint8Array | undefined
        if (ref && typeof ref === 'object' && typeof (ref as { part?: unknown }).part === 'string') {
          file = parts.claim(ref as PartRef, page)
          if (!file) { send({ ok: false, error: PARTS_GONE } satisfies PopupReply); return true }
          m = { ...(m as PopupMsg), args: args.map((a, i) => (i === n ? file : a)) }
        }
        // state, email and plan (without `true`, which asks the server) read only stored values: answer beside the queue.
        const stored = (op === 'state' || op === 'email' || op === 'plan') && args[0] !== true
        const direct = (DESKTOP_OPS as readonly string[]).includes(op) || op === 'lock' || op === 'signOut' || op === 'leave' || stored
        const todo: Array<() => Promise<unknown>> = []
        // The shell's and lock screen's watchers poll read-only ops every 1-1.5 s: those are not user requests and must not keep postponing the health report.
        const now = () => handlePopup(pass, host, m as PopupMsg, parts, page, desktop, hc, deferTo(todo))
        const go = () => serial(now)
        // After a write, the worker's held lists are pulled again right behind the reply (the next message queues after it).
        // Not after the later steps of an import: they come by themselves, and vaults() counts as activity.
        if (CHANGES_ITEMS.test(op) && !direct && op !== 'emptyOldTrash' && op !== 'importContinue' && op !== 'importCancel') todo.push(async () => { for (const v of await pass.vaults()) await pass.items(v.id) })
        const again = op === 'healthReport' && args[1] === true // "Check again" is a user request: it does not wait for a quiet moment
        const run = direct ? now()
          : BESIDE.has(op) ? (op === 'healthReport' && !again ? quiet() : user(Promise.resolve())).then(now)
          : PASSIVE_OPS.has(op) ? go() : user(go())
        run.then((r) => {
          // A reply the browser refuses (too long) must not leave the page waiting.
          try { send(r) } catch { send({ ok: false, error: 'That is too big to show in the extension.' } satisfies PopupReply) }
          flush(todo)
        }, (e) => send(errorReply(e))).finally(() => file?.fill(0))
        return true
      }
      if (!m || typeof m.t !== 'string') return false
      const fromFrame = isInpageFrame(host, sender)
      const pageUrl = fromFrame ? undefined : senderUrl(host, sender)
      if (!fromFrame && !pageUrl) return false
      const tab = sender.tab!.id!
      // The frame's own traffic (task 28). The content script opens it (and so tells the worker which page the tab is on: the browser's
      // sender.url of the content script; a frame has no tab URL of its own to give); the frame reads its opening, answers events and asks for an unlock.
      if (m.t === 'frameOpen') {
        if (fromFrame) return false
        // The token is the one the content script put in the iframe's address fragment (inside its closed shadow root): the first frame to show it is the frame of this record.
        const token = (m as { token?: unknown }).token
        if (typeof token !== 'string' || token.length < 16) return false
        void host.store.set({ [okey(tab)]: { open: (m as { open: FrameOpen }).open, url: pageUrl, token } }).then(() => send({ ok: true }))
        return true
      }
      const frameOnly = m.t === 'frameInit' || m.t === 'frameEvent' || m.t === 'frameUnlock' || FRAME_ASKS.includes(m.t as string)
      if (frameOnly !== fromFrame && (frameOnly || fromFrame && ((m.t as string) === 'submitted' || (m.t as string) === 'submittedCard'))) return false // the page's typing reaches the worker from the content script only
      if (!fromFrame) delete (m as { full?: unknown }).full // the password of a pending offer goes to the frame only
      type Rec = { open: FrameOpen; url: string; token?: string; bound?: { frameId?: number; documentId?: string } }
      const go = (url: string, rec?: Rec): boolean => {
      if (m.t === 'frameEvent') {
        // Relayed as it is to this tab's top frame: only the extension can send it there, and the page can read none of it.
        void host.sendToTab(tab, { t: 'frameEvent', ev: (m as { ev: FrameEvent }).ev })
        if ((m as { ev: FrameEvent }).ev?.t === 'close') void host.store.remove([okey(tab)]) // the record lives as long as the card
        send({ ok: true }); return true
      }
      if (m.t === 'frameUnlock') {
        if (!desktop) { send({ ok: false, error: 'not_paired' }); return true }
        desktop.unlockWithDesktop().then(() => send({ ok: true }), (e) => {
          const msg = String((e as Error)?.message ?? e)
          send({ ok: false, error: /not_paired/.test(msg) ? 'not_paired' : /refus|cancel|denied|declin/i.test(msg) ? 'cancelled' : 'failed' })
        })
        return true
      }
      if (m.t === 'frameCopy') {
        const text = (m as { text?: unknown }).text
        if (typeof text !== 'string' || text.length < 1 || text.length > 4096 || !host.copyText) { send({ ok: false }); return true }
        void host.copyText(text, true).then((ok) => send({ ok: !!ok }), () => send({ ok: false }))
        return true
      }
      if (m.t === 'openPlans') { host.openPlans?.(); send({ ok: true }); return true }
      void host.store.set({ [skey(tab)]: url, [LAST]: tab })
      if (m.t === 'save' || m.t === 'submitted' || (m.t as string).toLowerCase().includes('card')) hc.c = undefined
      const todo: Array<() => Promise<unknown>> = []
      const run = user(serial(async () => {
        // Backstop for a lock that did not come through pass.lock (the desktop app locking us): nothing pending survives it.
        if ((await pass.state()) !== 'unlocked') await host.store.remove([pkey(tab), ckey(tab), gkey(tab), ukey(tab)])
        return (KIND_MSGS as readonly string[]).includes(m.t) ? handleKind(pass, host.store, host.settings, m as unknown as KindMsg, url, tab, host.copyText, fromFrame) : handle(pass, host.store, host.settings, m as Msg, url, tab, deferTo(todo))
      }))
      // A fill's bookkeeping (the use count: requests of its own, and it holds the one queue meanwhile) waits for a quiet moment.
      // A pick in the frame goes straight to the page's field: the login (or code) is sent to the content script and never to the frame.
      const toPage = (r: Reply | KindReply): Reply | KindReply => {
        if (!fromFrame) return r
        const x = r as Reply & KindReply
        if ((m.t === 'fill' || (m.t as string) === 'fillOther') && x.ok && x.data) {
          void host.sendToTab(tab, { t: 'frameEvent', ev: { t: 'fill', username: x.data.username, password: x.data.password, at: (m as { at?: number }).at } satisfies FrameEvent })
          const { data: _d, ...rest } = x
          return rest
        }
        if ((m.t as string) === 'fillKind' && x.values) {
          if (!(m as { copy?: boolean }).copy && x.values.otp) void host.sendToTab(tab, { t: 'frameEvent', ev: { t: 'otp', code: x.values.otp } satisfies FrameEvent })
          const { values: _v, ...rest } = x
          return rest
        }
        return r
      }
      run.then((r) => { send(toPage(r)); flush(todo, quietMs && RECORD_QUIET_MS) }, (e) =>
        send({ ok: false, error: e instanceof Locked ? 'locked' : (e as Error).message } satisfies Reply))
      return true
      }
      if (!fromFrame) return go(pageUrl!)
      // The frame: the site is the one the content script reported for this tab when it opened the frame, never anything in the message.
      void host.store.get([okey(tab)]).then(async (g) => {
        const rec = g[okey(tab)] as Rec | undefined
        const no = () => send({ ok: false, error: 'unavailable' })
        if (!rec || !fillableUrl(rec.url)) return no()
        // The tab must still be on the page the record was made for (a navigation leaves a stale record behind).
        const now = sender.tab?.url
        if (now) { try { if (new URL(now).origin !== new URL(rec.url).origin) return no() } catch { return no() } }
        if (m.t === 'frameInit') {
          // One use: the frame that shows this open's token is bound to it; autoUnlock is handed out once and cleared, so a reload cannot ask Touch ID again.
          if (rec.bound || !rec.token || (m as { token?: unknown }).token !== rec.token) return no()
          await host.store.set({ [okey(tab)]: { ...rec, bound: { frameId: sender.frameId, documentId: sender.documentId }, open: { ...rec.open, autoUnlock: false } } })
          return send({ ok: true, open: rec.open })
        }
        // Everything else from a sub-frame of the tab: only from the frame that was bound by the token.
        if (!rec.bound || rec.bound.frameId !== sender.frameId || rec.bound.documentId !== sender.documentId) return no()
        go(rec.url, rec)
      })
      return true
    },
    /** A tab came to the front: it becomes the vault tab's fill target when we have seen its page. */
    async activated(tab: number) {
      if ((await host.store.get([skey(tab)]))[skey(tab)]) await host.store.set({ [LAST]: tab })
    },
    async tabClosed(tab: number) { await host.store.remove([pkey(tab), fkey(tab), skey(tab), ckey(tab), gkey(tab), ukey(tab), okey(tab)]) },
  }
}
