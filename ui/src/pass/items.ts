// Items and the browser fill/save logic (used by the background worker for the content script).
import type { PassCore } from './core.ts'
import { DEFAULT_GEN, Locked } from './types.ts'
import type { Field, FillData, GenOptions, Item, ItemRow, KeyEntrySecrets, LoginMatch, SaveDecision, SessionLike, TotpState } from './types.ts'
import { fillableUrl, hostOf } from '../detect.ts'
import { byFit, siteFit, urlMatchesOtp } from '../list.ts'
import type { SiteFit } from '../list.ts'
import { endSession, noteLost } from './lock.ts'
import { emitVaultChanged, ensureLive, isLive, onVaultChanged } from './live.ts'
import { mayWrite, planRefusalIn } from './plan-state.ts'
import { attachSnapshot } from './snapshot.ts'
import { asArchived, asFavorite, asPinned, asRestored, asTrashed, mapConflict, normalizeTotp, prepareItem, withUrl } from '../edit.ts'

export { createQueue } from './queue.ts'
const sessionGone = (e: unknown): boolean => /^\s*http 401\b|session_ended/i.test(e instanceof Error ? e.message : String(e))
/** The vault was deleted, or this person was taken out of it: a 403 or 404 that is not about the plan. */
const vaultGone = (msg: string): boolean => /^\s*http (403|404)\b/i.test(msg) && !planRefusalIn(msg)

/** A wasm session call: the session object queues every async method itself (attachSnapshot's wrapper, the one queue; the
 *  list is QUEUED in snapshot.ts and a test fails on an async method missing from it), so this attaches the wrapper if no
 *  unlock path did, then runs `fn`. A 401 marks the session ended (KV `ended`, no `session`) and drops it so the lock screen
 *  shows its ended view. The unsaved draft is not kept. `write`: this call changes something, so the lock screen says that it was lost. */
export async function serialise<T>(core: PassCore, fn: () => Promise<T>, write = false): Promise<T> {
  attachSnapshot(core)
  try { return await fn() } catch (e) {
    if (sessionGone(e) && core.session) {
      if (write) core.lostWrite = true
      try { await endSession(core) } finally { core.dropSession() } // storage that fails never keeps it open
    } else if (write && !core.session && !(e instanceof Locked)) { core.cutWrite = true; await noteLost(core) } // a lock stopped it, or another call met the end first
    throw e
  }
}

const rowsOf = (r: { items: any[] }): ItemRow[] =>
  r.items.filter((i) => !i.deleted && i.item).map((i) => ({ id: i.id, revision: i.revision, item: i.item as Item }))

// The list per vault, in memory for one unlock (dropped on every lock): after the first full pull a refresh asks only for what
// changed since the revision this list last saw. Stateless pullItems(since), not the session cache's pullChanged: other callers'
// full pulls (sidebar counts, the item view) move that cache's revision on, and a delta from it then misses this list's changes.
// `at`: when the list was last pulled. `dirty`: a live "vault changed" arrived (a refresh is on its way). `hard`: our own write; the
// next answer pulls first. `seq` tells a pull that a change came in while it ran.
type VaultList = { revision: number; rows: Map<string, ItemRow>; at: number; dirty: boolean; hard: boolean; seq: number; unread: number }
const lists = new WeakMap<PassCore, Map<string, VaultList>>()
type VaultSnap = { vaults: { id: string }[]; at: number }
const snaps = new WeakMap<PassCore, VaultSnap>()
function listsOf(core: PassCore): Map<string, VaultList> {
  let m = lists.get(core)
  if (!m) {
    const cache = (m = new Map()); lists.set(core, cache)
    const off = onVaultChanged((id) => {
      const l = cache.get(id)
      if (!l) return
      l.seq++; l.dirty = true // the next answer pulls it again after its reply; the extension's broker pulls it right away
    })
    core.onLock(() => { off(); lists.delete(core); snaps.delete(core) })
  }
  return m
}
/** Our own write to a vault: the cached list is behind until the next pull, which the next answer waits for. */
export function wrote(core: PassCore, ...vaultIds: string[]): void {
  for (const id of vaultIds) { const l = lists.get(core)?.get(id); if (l) { l.hard = true; l.seq++ } }
}
/** The same for every vault: a call that may have written in any of them. */
export function wroteAll(core: PassCore): void { wrote(core, ...(lists.get(core)?.keys() ?? [])) }
/** Drops the cached lists and the vault snapshot: the next answer lists and pulls in full (a full sync after the plan returned). */
export function dropLists(core: PassCore): void {
  lists.get(core)?.clear()
  snaps.delete(core)
}

// The "Beebeeb Pass" entry keeps its hidden fields in an envelope of their own. The session puts them there for the own entries it
// has read; one that could not be done now is tried again with a later answer.
const SEAL_AGAIN_MS = 60_000
/** Per session, so per unlock. `again`: an answer with an entry came in during the run. */
type Sealing = { running: boolean; again: boolean; left: number; at: number }
const sealing = new WeakMap<SessionLike, Sealing>()
const sealDue = (s: SessionLike): boolean => { const x = sealing.get(s); return !!x && x.left > 0 && Date.now() - x.at >= SEAL_AGAIN_MS }

/** Runs behind the list, never in front of it, one at a time per session. An error shows nothing: the entry stays as it is. */
function sealEntries(core: PassCore, s: SessionLike): void {
  if (!s.sealKeyEntries || !mayWrite(core.plan)) return
  let x = sealing.get(s)
  if (!x) sealing.set(s, (x = { running: false, again: false, left: 0, at: 0 }))
  if (x.running) { x.again = true; return }
  const run = x
  run.running = true
  const open = () => core.session === s && s.isUnlocked() && mayWrite(core.plan)
  void (async () => {
    do {
      run.again = false
      run.at = Date.now()
      try {
        const r = await runner(async () => (open() ? serialise(core, () => s.sealKeyEntries!()) : undefined))
        if (!r) break
        run.left = r.left
        for (const id of new Set(r.sealed.map((e) => e.vault_id))) { wrote(core, id); emitVaultChanged(id) } // the lists hold the old revision
      } catch { run.left = 1 } // tried again after SEAL_AGAIN_MS
    } while (run.again && open())
    run.running = false
  })()
}

/** Not core.s(): a list refresh (also one a socket event started) is not user activity, so it must not push the auto-lock out. */
export async function items(core: PassCore, vaultId: string): Promise<ItemRow[]> {
  return (await listWith(core, vaultId)).rows
}
/** The cached list and the number of live items of the vault this version can't read (`unread` of the list answer). */
export async function listWith(core: PassCore, vaultId: string): Promise<{ rows: ItemRow[]; unread: number }> {
  const rows = await pullList(core, vaultId)
  return { rows, unread: lists.get(core)?.get(vaultId)?.unread ?? 0 }
}
/** How many live items of the vault this version can't read; pulls the vault's list when there is no fresh one. */
export async function unread(core: PassCore, vaultId: string): Promise<number> {
  const l = lists.get(core)?.get(vaultId)
  if (l && !l.hard && !lagging(core, l)) return l.unread
  return (await listWith(core, vaultId)).unread
}
async function pullList(core: PassCore, vaultId: string): Promise<ItemRow[]> {
  const s = core.session ?? core.s() // no session: s() throws Locked
  if (core.session && !s.isUnlocked()) throw new Locked()
  const cache = typeof core.onLock === 'function' ? listsOf(core) : undefined // a bare core (tests) keeps no list
  ensureLive(core, () => [...(cache?.keys() ?? [])])
  const have = cache?.get(vaultId)
  const seq = have?.seq ?? 0
  const since = have?.revision ?? 0
  const r = await serialise(core, () => (s.pullRows ? s.pullRows(vaultId, since) : s.pullItems(vaultId, since))) // behind the queue: recordUse holds &mut on the wasm object
    .catch((e) => { if (vaultGone(e instanceof Error ? e.message : String(e))) forgetVaults(core); throw e }) // the next answer lists again, without it
  if (sealDue(s) || r.items.some((i: { deleted?: boolean; item?: Item }) => !i.deleted && i.item && isKeyEntry(i.item))) sealEntries(core, s)
  if (!have) {
    const rows = rowsOf(r)
    if (cache && core.session === s) cache.set(vaultId, { revision: r.revision ?? 0, rows: new Map(rows.map((x) => [x.id, x])), at: Date.now(), dirty: false, hard: false, seq: 0, unread: r.unread ?? 0 })
    return rows
  }
  have.at = Date.now()
  have.unread = r.unread ?? 0
  if (have.seq === seq) { have.dirty = false; have.hard = false }
  for (const i of r.items) {
    if (i.deleted || !i.item) have.rows.delete(i.id)
    else have.rows.set(i.id, { id: i.id, revision: i.revision, item: i.item as Item })
  }
  have.revision = Math.max(have.revision, r.revision ?? 0)
  return [...have.rows.values()]
}

export async function totp(core: PassCore, secret: string): Promise<TotpState> {
  if (!core.env.totpState) throw new Error('totp unavailable')
  if (!core.session?.isUnlocked()) throw new Locked() // a locked vault shows no codes; not core.s(): a code tick is not activity
  return core.env.totpState(secret, Math.floor(Date.now() / 1000))
}

const codesOf = (item: Item): string[] => [item.totp, ...[...item.fields, ...(item.sections ?? []).flatMap((s) => s.fields)].filter((f) => f.kind === 'otp').map((f) => f.value)].filter((x): x is string => !!x).map((x) => normalizeTotp(x))
/** Only a secret that is new against `base` is checked: one that stood there already never holds back another edit. */
async function checkTotp(core: PassCore, item: Item, base?: Item | null) {
  if (!core.env.totpState) return
  const had = new Set(base ? codesOf(base) : [])
  for (const s of codesOf(item)) {
    if (!s || had.has(s)) continue
    try { await core.env.totpState(s, Math.floor(Date.now() / 1000)) } catch { throw new Error('That one-time code secret is not valid.') }
  }
}

/** `draft` is the stored item with nothing changed but its flags or its passkeys. */
async function sameValues(core: PassCore, vaultId: string, itemId: string, draft: Item): Promise<boolean> {
  const row = (await items(core, vaultId).catch((): ItemRow[] => [])).find((r) => r.id === itemId)
  const values = (i: Item) => JSON.stringify({ ...i, trashed: 0, archived: 0, favorite: 0, pinned: 0, updated: 0, passkeys: 0 }, sortKeys)
  return !!row && values(row.item) === values(draft)
}
const sortKeys = (_k: string, v: unknown) => (v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1))) : v)

/** Edit in the popup: clean the draft, check the one-time secret, push. */
/** With `base` (the copy the editor opened) an edit another device got in front of is merged; only a field both changed is refused.
 *  The "Beebeeb Pass" entry takes the plain save: its session keeps the values the page never held. */
export async function saveItem(core: PassCore, vaultId: string, itemId: string, draft: Item, baseRevision: number, base?: Item | null): Promise<number> {
  // A move to Trash (not an editor's save, which brings `base`) keeps the item as it is: a value the editor would refuse must not hold it back.
  const trash = !!draft.trashed && !base
  let item = draft
  if (!trash) {
    try { item = prepareItem(draft); await checkTotp(core, item, base) } catch (e) {
      // So must it not hold back a restore, a star, a pin, an archive or a removed passkey: the values are the stored ones then.
      if (base || !(await sameValues(core, vaultId, itemId, draft))) throw e
      item = draft
    }
  }
  try {
    return await serialise(core, () => {
      const s = core.s()
      return base && !isKeyEntry(base) && s.saveItemFrom ? s.saveItemFrom(vaultId, itemId, item, base, baseRevision) : s.saveItem(vaultId, itemId, item, baseRevision)
    }, true)
  } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
}
/** The editor's draft laid over the item as it is now (wasm, the crate's merge): what was typed stays. */
export async function rebaseItem(core: PassCore, draft: Item, base: Item, latest: Item): Promise<{ item: Item; clash: boolean }> {
  return (await serialise(core, async () => core.s().rebaseItem!(draft, base, latest))) as { item: Item; clash: boolean }
}
export async function createItem(core: PassCore, vaultId: string, draft: Item): Promise<string> {
  const item = prepareItem(draft)
  await checkTotp(core, item)
  const id = crypto.randomUUID()
  try { await serialise(core, () => core.s().saveItem(vaultId, id, item, 0), true) } finally { wrote(core, vaultId) }
  return id
}
export async function deleteItem(core: PassCore, vaultId: string, itemId: string, baseRevision: number): Promise<void> {
  try { await serialise(core, () => core.s().deleteItem(vaultId, itemId, baseRevision), true) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
}

/** The "Beebeeb Pass" entry: never a login, whatever its type says. */
export const isKeyEntry = (item: Item): boolean => item.type === 'account' || item.bb_account === true
/** The secret of the item's first one-time code: its own, else the first field of the kind otp, also in a section. */
export function firstCode(item: Pick<Item, 'totp' | 'fields' | 'sections'>): string | undefined {
  if (item.totp?.trim()) return item.totp
  return [...item.fields, ...(item.sections ?? []).flatMap((s) => s.fields)].find((f) => f.kind === 'otp' && f.value.trim())?.value
}
const isLogin = (item: Item): boolean => item.type === 'login' && !isKeyEntry(item)

/** The entry's words (also earlier ones) and password, after the wasm session checked the account password (with the server; offline against the sealed key). */
export async function revealKeyEntry(core: PassCore, vaultId: string, itemId: string, password: string): Promise<KeyEntrySecrets> {
  if (!core.s().revealKeyEntry) throw new Error('This item cannot be opened here.')
  const sealed = await core.sealedBytes()
  return serialise(core, () => core.s().revealKeyEntry!(vaultId, itemId, password, sealed))
}

export async function generate(core: PassCore, o: GenOptions = DEFAULT_GEN): Promise<string> {
  if (!core.env.generate) throw new Error('password generator unavailable')
  return core.env.generate(o)
}
export async function entropy(core: PassCore, o: GenOptions): Promise<number> {
  if (!core.env.entropy) throw new Error('password generator unavailable')
  return core.env.entropy(o)
}

// Trash, archive, favourite and pin are item fields: each is one normal save at the revision the caller read.
async function patch(core: PassCore, vaultId: string, row: ItemRow, next: Item): Promise<number> {
  try { return await serialise(core, () => core.s().saveItem(vaultId, row.id, next, row.revision), true) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
}
/** Delete = move to the trash (kept at least 30 days). */
export const trashItem = (core: PassCore, vaultId: string, row: ItemRow) => patch(core, vaultId, row, asTrashed(row.item))
export const restoreItem = (core: PassCore, vaultId: string, row: ItemRow) => patch(core, vaultId, row, asRestored(row.item))
export const setFavorite = (core: PassCore, vaultId: string, row: ItemRow, on: boolean) => patch(core, vaultId, row, asFavorite(row.item, on))
export const setPinned = (core: PassCore, vaultId: string, row: ItemRow, on: boolean) => patch(core, vaultId, row, asPinned(row.item, on))
export const setArchived = (core: PassCore, vaultId: string, row: ItemRow, on: boolean) => patch(core, vaultId, row, asArchived(row.item, on))
/** For good: a normal delete at the revision read. */
export const purgeItem = (core: PassCore, vaultId: string, row: ItemRow) => deleteItem(core, vaultId, row.id, row.revision)
/** Same core call as PassApi.moveItem (wasm moveItem(from, to, itemId)). */
export async function moveItem(core: PassCore, from: string, to: string, itemId: string): Promise<void> {
  const s = core.s()
  if (!s.moveItem) throw new Error('Moving items is not available.')
  try { await serialise(core, () => s.moveItem!(from, to, itemId), true) } finally { wrote(core, from, to) }
}

// ---- browser fill / save ----

// The browser's answers (match, list, fill) come from the lists this unlock already holds, never from a round trip of their own: when
// the live socket is up a change reaches us as an event, and without it a list pulled in the last 30 s counts. An older list is
// answered from anyway and pulled again right after (in the background, behind whatever the user asks next).
const FRESH_MS = 30_000
const VAULTS_LIVE_MS = 30 * 60_000
const refreshing = new WeakSet<PassCore>()
const lagging = (core: PassCore, l: VaultList): boolean => l.dirty || (!isLive(core) && Date.now() - l.at > FRESH_MS)

type Runner = <T>(fn: () => Promise<T>) => Promise<T>
let runner: Runner = (fn) => fn()
/** The extension's worker runs every wasm call alone, in one queue (a call that overlaps another throws "recursive use"); its broker
 *  hands that queue here so a background refresh takes a slot per step instead of running beside a fill. The web app needs none. */
export function setBackgroundRunner(r: Runner): void { runner = r }
let slot: Runner = (fn) => fn()
/** The same queue without the wait for a quiet moment: for the first step of a job that then runs beside it (a file, the health check). */
export function setSlotRunner(r: Runner): void { slot = r }
export function inSlot<T>(fn: () => Promise<T>): Promise<T> { return slot(fn) }

/** Pulls what is behind (the vault list when old, every list that is dirty or old), one queue slot per step so a fill gets in between.
 *  Never throws, never counts as activity. */
function refreshLater(core: PassCore): void {
  if (refreshing.has(core)) return
  refreshing.add(core)
  void (async () => {
    try {
      const s = core.session
      const vaults = await runner(async () => {
        if (!s?.isUnlocked()) return undefined
        const snap = snaps.get(core)
        if (snap && Date.now() - snap.at <= (isLive(core) ? VAULTS_LIVE_MS : FRESH_MS)) return snap.vaults
        const listed = (await serialise(core, () => s.listVaults())) as { id: string }[]
        if (core.session === s) snaps.set(core, { vaults: listed, at: Date.now() })
        return listed
      })
      for (const v of vaults ?? []) {
        await runner(async () => {
          const l = lists.get(core)?.get(v.id)
          if (!l || l.hard || lagging(core, l)) await items(core, v.id) // only what is behind
        })
      }
    } catch { /* the next answer tries again */ } finally { refreshing.delete(core) }
  })()
}

/** A fresh vault listing (the app asked for one): the cached answers use it. */
export function noteVaults(core: PassCore, vaults: { id: string }[]): void {
  if (lists.has(core)) snaps.set(core, { vaults: vaults.map((v) => ({ id: v.id })), at: Date.now() })
}
/** The vault list changed (created, renamed, deleted): the next answer lists again. `left`: a vault this person left, its held rows go too. */
export function forgetVaults(core: PassCore, left?: string): void { snaps.delete(core); if (left) lists.get(core)?.delete(left) }

/** The vault ids, from the last listing (which the first answer of an unlock makes). */
async function vaultIds(core: PassCore): Promise<{ id: string }[]> {
  const snap = snaps.get(core)
  if (snap) {
    if (Date.now() - snap.at > (isLive(core) ? VAULTS_LIVE_MS : FRESH_MS)) refreshLater(core)
    return snap.vaults
  }
  const vaults = (await serialise(core, () => core.s().listVaults())) as { id: string }[]
  if (core.session && typeof core.onLock === 'function') { listsOf(core); snaps.set(core, { vaults, at: Date.now() }) }
  return vaults
}
/** One vault's rows: the held list when there is one (and no write of ours waits to be seen), else a pull. */
async function heldRows(core: PassCore, vaultId: string): Promise<ItemRow[]> {
  const l = lists.get(core)?.get(vaultId)
  if (!l || l.hard) return items(core, vaultId)
  if (lagging(core, l)) refreshLater(core)
  return [...l.rows.values()]
}

/** Logins that belong to the page's site, across all vaults: this page first, then this host, then its other addresses.
 *  `otp`: only those whose one-time code may go there, which is stricter. Locked → throws Locked. */
export async function matches(core: PassCore, pageUrl: string, otp = false): Promise<LoginMatch[]> {
  if (!fillableUrl(pageUrl)) return []
  core.s() // Locked when locked; counts as activity (a click on a card is the user)
  const out: { m: LoginMatch; fit?: SiteFit }[] = []
  for (const v of await vaultIds(core)) {
    for (const row of await heldRows(core, v.id)) {
      if (!isLogin(row.item)) continue
      const fit = siteFit(row.item, pageUrl)
      if (!(otp ? row.item.urls.some((u) => urlMatchesOtp(u, pageUrl)) : fit)) continue
      out.push({ m: { vaultId: v.id, row, ...(fit ? { tier: fit.tier } : {}), ...(fit?.site ? { site: fit.site } : {}) }, fit })
    }
  }
  return out.sort((a, b) => byFit(a.fit, b.fit) || a.m.row.item.title.localeCompare(b.m.row.item.title)).map((x) => x.m)
}

export async function allLogins(core: PassCore): Promise<LoginMatch[]> {
  core.s()
  const out: LoginMatch[] = []
  for (const v of await vaultIds(core)) {
    for (const row of await heldRows(core, v.id)) {
      if (isLogin(row.item)) out.push({ vaultId: v.id, row })
    }
  }
  return out.sort((a, b) => a.row.item.title.localeCompare(b.row.item.title))
}
export async function findLogin(core: PassCore, vaultId: string, itemId: string): Promise<LoginMatch | undefined> {
  core.s()
  return (await heldRows(core, vaultId)).filter((r) => r.id === itemId && isLogin(r.item)).map((row) => ({ vaultId, row }))[0]
}
/** After filling a login from another site: remember this site on the item and push. */
export async function addSiteTo(core: PassCore, pageUrl: string, vaultId: string, itemId: string): Promise<void> {
  const m = await findLogin(core, vaultId, itemId)
  if (!m) throw new Error('that login no longer exists')
  const next = withUrl(m.row.item, new URL(pageUrl).origin)
  if (next === m.row.item) return
  try { await serialise(core, () => core.s().saveItem(vaultId, itemId, next, m.row.revision), true) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
}

/** The secret to fill. Re-checks the site match, so a compromised page cannot ask for another site's login. */
export async function fillData(core: PassCore, vaultId: string, itemId: string, pageUrl: string): Promise<FillData> {
  const m = (await matches(core, pageUrl)).find((x) => x.vaultId === vaultId && x.row.id === itemId)
  if (!m) throw new Error('no matching login for this site')
  return { ...loginCreds(m.row.item) }
}

/** `new` → offer save, `update` → offer to change the password, `none` → nothing to do. */
export async function saveDecision(core: PassCore, pageUrl: string, username: string, password: string): Promise<SaveDecision> {
  return decideSave(await matches(core, pageUrl), username, password)
}

/** The vaults of this person first: a vault of somebody else is never where something goes without being asked. */
const isOwn = (v: { role?: string }): boolean => v.role === 'owner'
export const ownVault = <T extends { role?: string }>(all: T[]): T | undefined => all.find(isOwn)
/** The vault that opens by itself, and where something new goes when none was picked. One of somebody else only when there is no own one. */
export const startVault = <T extends { role?: string }>(all: T[]): T | undefined => ownVault(all) ?? all.find((v) => v.role !== 'viewer') ?? all[0]
export const ownFirst = <T extends { role?: string }>(all: T[]): T[] => [...all.filter(isOwn), ...all.filter((v) => !isOwn(v))]

export async function saveLogin(core: PassCore, pageUrl: string, username: string, password: string): Promise<void> {
  const vault = ownVault((await serialise(core, () => core.s().listVaults())) as { id: string; role?: string }[])
  if (!vault) throw new Error('no vault to save into')
  const host = hostOf(pageUrl)
  const now = Date.now()
  const item: Item = {
    type: 'login', title: host.replace(/^www\./, ''), urls: [new URL(pageUrl).origin], notes: '', created: now, updated: now,
    fields: [
      { id: 'username', name: 'Username', kind: 'text', value: username },
      { id: 'password', name: 'Password', kind: 'hidden', value: password },
    ],
  }
  try { await serialise(core, () => core.s().saveItem(vault.id, crypto.randomUUID(), item, 0), true) } finally { wrote(core, vault.id) }
}

export async function updatePassword(core: PassCore, pageUrl: string, vaultId: string, itemId: string, password: string): Promise<void> {
  const m = (await matches(core, pageUrl)).find((x) => x.vaultId === vaultId && x.row.id === itemId)
  if (!m) throw new Error('no matching login for this site')
  const item: Item = { ...m.row.item, updated: Date.now(),
    fields: m.row.item.fields.map((f) => (f.id === credFields(m.row.item).pw?.id ? { ...f, value: password } : f)) }
  try { await serialise(core, () => core.s().saveItem(vaultId, itemId, item, m.row.revision), true) } finally { wrote(core, vaultId) }
}

export async function copy(core: PassCore, text: string): Promise<void> {
  core.touch()
  await core.env.writeClipboard(text)
}

export function credFields(item: Item): { user?: Field; pw?: Field } {
  const user = item.fields.find((f) => f.kind !== 'hidden' && f.kind !== 'otp' && /user|e-?mail|login/i.test(f.name))
  if (isKeyEntry(item)) return { user } // its first hidden field is the 12 words
  const pw = item.fields.find((f) => f.kind === 'hidden' && /pass/i.test(f.name)) ?? item.fields.find((f) => f.kind === 'hidden')
  return { user, pw }
}
export function loginCreds(item: Item): FillData {
  const { user, pw } = credFields(item)
  return { username: user?.value ?? '', password: pw?.value ?? '' }
}

/** Same username + same password: nothing. Same username + new password: update, a login of this host before one of another
 *  address of the site (`savedFor` names that address). Without a username only the one login of this host. Else save new. */
export function decideSave(matches: LoginMatch[], username: string, password: string): SaveDecision {
  if (!password) return { kind: 'none' }
  const creds = matches.map((m) => ({ m, c: loginCreds(m.row.item) }))
  if (creds.some((x) => x.c.password === password && (!username || x.c.username === username))) return { kind: 'none' }
  const here = creds.filter((x) => x.m.tier !== 'site')
  const same = here.find((x) => x.c.username === username)
    ?? (username ? creds.find((x) => x.c.username === username) : here.length === 1 ? here[0] : undefined)
  if (same) return { kind: 'update', vaultId: same.m.vaultId, itemId: same.m.row.id, title: same.m.row.item.title, ...(same.m.site ? { savedFor: same.m.site } : {}) }
  return { kind: 'new' }
}
