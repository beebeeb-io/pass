// Items and the browser fill/save logic (used by the background worker for the content script).
import type { PassCore } from './core.ts'
import { DEFAULT_GEN, Locked } from './types.ts'
import type { Field, FillData, GenOptions, Item, ItemRow, LoginMatch, SaveDecision, TotpState } from './types.ts'
import { fillableUrl, hostOf, urlMatches, urlMatchesOtp } from '../detect.ts'
import { endSession } from './lock.ts'
import { ensureLive, isLive, onVaultChanged } from './live.ts'
import { attachSnapshot } from './snapshot.ts'
import { asArchived, asFavorite, asPinned, asRestored, asTrashed, mapConflict, normalizeTotp, prepareItem, TRASH_KEEP_MS, withUrl } from '../edit.ts'

export { createQueue } from './queue.ts'
const sessionGone = (e: unknown): boolean => /^\s*http 401\b|session_ended/i.test(e instanceof Error ? e.message : String(e))

/** A wasm session call: the session object queues every async method itself (attachSnapshot's wrapper, the one queue; the
 *  list is QUEUED in snapshot.ts and a test fails on an async method missing from it), so this attaches the wrapper if no
 *  unlock path did, then runs `fn`. A 401 marks the session ended (KV `ended`, no `session`) and drops it so the lock screen
 *  shows its ended view. The unsaved draft is not kept. */
export async function serialise<T>(core: PassCore, fn: () => Promise<T>): Promise<T> {
  attachSnapshot(core)
  try { return await fn() } catch (e) {
    if (sessionGone(e) && core.session) {
      await endSession(core)
      await core.env.local.set({ ended: { at: Date.now(), reason: 'revoked' } })
      core.dropSession()
    }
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
type VaultList = { revision: number; rows: Map<string, ItemRow>; at: number; dirty: boolean; hard: boolean; seq: number }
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

/** Not core.s(): a list refresh (also one a socket event started) is not user activity, so it must not push the auto-lock out. */
export async function items(core: PassCore, vaultId: string): Promise<ItemRow[]> {
  const s = core.session ?? core.s() // no session: s() throws Locked
  if (core.session && !s.isUnlocked()) throw new Locked()
  const cache = typeof core.onLock === 'function' ? listsOf(core) : undefined // a bare core (tests) keeps no list
  ensureLive(core, () => [...(cache?.keys() ?? [])])
  const have = cache?.get(vaultId)
  const seq = have?.seq ?? 0
  const r = await serialise(core, () => s.pullItems(vaultId, have?.revision ?? 0)) // behind the queue: recordUse holds &mut on the wasm object
  if (!have) {
    const rows = rowsOf(r)
    if (cache && core.session === s) cache.set(vaultId, { revision: r.revision ?? 0, rows: new Map(rows.map((x) => [x.id, x])), at: Date.now(), dirty: false, hard: false, seq: 0 })
    return rows
  }
  have.at = Date.now()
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

async function checkTotp(core: PassCore, item: Item) {
  if (!core.env.totpState) return
  const secrets = [item.totp, ...[...item.fields, ...(item.sections ?? []).flatMap((s) => s.fields)].filter((f) => f.kind === 'totp').map((f) => f.value)].filter((x): x is string => !!x)
  for (const s of secrets) {
    try { await core.env.totpState(normalizeTotp(s), Math.floor(Date.now() / 1000)) } catch { throw new Error('That one-time code secret is not valid.') }
  }
}

/** Edit in the popup: clean the draft, check the one-time secret, push. */
export async function saveItem(core: PassCore, vaultId: string, itemId: string, draft: Item, baseRevision: number): Promise<number> {
  const item = prepareItem(draft)
  await checkTotp(core, item)
  try { return await serialise(core, () => core.s().saveItem(vaultId, itemId, item, baseRevision)) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
}
export async function createItem(core: PassCore, vaultId: string, draft: Item): Promise<string> {
  const item = prepareItem(draft)
  await checkTotp(core, item)
  const id = crypto.randomUUID()
  try { await serialise(core, () => core.s().saveItem(vaultId, id, item, 0)) } finally { wrote(core, vaultId) }
  return id
}
export async function deleteItem(core: PassCore, vaultId: string, itemId: string, baseRevision: number): Promise<void> {
  try { await serialise(core, () => core.s().deleteItem(vaultId, itemId, baseRevision)) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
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
  try { return await serialise(core, () => core.s().saveItem(vaultId, row.id, next, row.revision)) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
}
/** Delete = move to the trash (kept 30 days). */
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
  try { await serialise(core, () => s.moveItem!(from, to, itemId)) } finally { wrote(core, from, to) }
}

/** Deletes the trashed items of a vault that were trashed before `Date.now() - olderThanMs` (default 30 days); resolves to the count. */
export async function purgeTrash(core: PassCore, vaultId: string, olderThanMs: number = TRASH_KEEP_MS): Promise<number> {
  const cut = Date.now() - olderThanMs
  let n = 0
  for (const row of await items(core, vaultId)) {
    if (row.item.trashed && row.item.trashed <= cut) { try { await core.s().deleteItem(vaultId, row.id, row.revision) } finally { wrote(core, vaultId) } n++ }
  }
  return n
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
/** The vault list changed (created, renamed, deleted): the next answer lists again. */
export function forgetVaults(core: PassCore): void { snaps.delete(core) }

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

/** Logins whose saved website matches the page, across all vaults. Locked → throws Locked. */
export async function matches(core: PassCore, pageUrl: string, otp = false): Promise<LoginMatch[]> {
  const match = otp ? urlMatchesOtp : urlMatches
  if (!fillableUrl(pageUrl)) return []
  core.s() // Locked when locked; counts as activity (a click on a card is the user)
  const out: LoginMatch[] = []
  for (const v of await vaultIds(core)) {
    for (const row of await heldRows(core, v.id)) {
      if (row.item.type === 'login' && row.item.urls.some((u) => match(u, pageUrl))) out.push({ vaultId: v.id, row })
    }
  }
  return out.sort((a, b) => a.row.item.title.localeCompare(b.row.item.title))
}

export async function allLogins(core: PassCore): Promise<LoginMatch[]> {
  const out: LoginMatch[] = []
  for (const v of (await serialise(core, () => core.s().listVaults())) as { id: string }[]) for (const row of await items(core, v.id)) if (row.item.type === 'login') out.push({ vaultId: v.id, row })
  return out.sort((a, b) => a.row.item.title.localeCompare(b.row.item.title))
}
export async function findLogin(core: PassCore, vaultId: string, itemId: string): Promise<LoginMatch | undefined> {
  core.s()
  return (await heldRows(core, vaultId)).filter((r) => r.id === itemId && r.item.type === 'login').map((row) => ({ vaultId, row }))[0]
}
/** After filling a login from another site: remember this site on the item and push. */
export async function addSiteTo(core: PassCore, pageUrl: string, vaultId: string, itemId: string): Promise<void> {
  const m = await findLogin(core, vaultId, itemId)
  if (!m) throw new Error('that login no longer exists')
  const next = withUrl(m.row.item, new URL(pageUrl).origin)
  if (next === m.row.item) return
  try { await core.s().saveItem(vaultId, itemId, next, m.row.revision) } catch (e) { throw mapConflict(e) } finally { wrote(core, vaultId) }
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

export async function saveLogin(core: PassCore, pageUrl: string, username: string, password: string): Promise<void> {
  const vault = ((await serialise(core, () => core.s().listVaults())) as { id: string }[])[0]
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
  try { await core.s().saveItem(vault.id, crypto.randomUUID(), item, 0) } finally { wrote(core, vault.id) }
}

export async function updatePassword(core: PassCore, pageUrl: string, vaultId: string, itemId: string, password: string): Promise<void> {
  const m = (await matches(core, pageUrl)).find((x) => x.vaultId === vaultId && x.row.id === itemId)
  if (!m) throw new Error('no matching login for this site')
  const item: Item = { ...m.row.item, updated: Date.now(),
    fields: m.row.item.fields.map((f) => (f.id === credFields(m.row.item).pw?.id ? { ...f, value: password } : f)) }
  try { await core.s().saveItem(vaultId, itemId, item, m.row.revision) } finally { wrote(core, vaultId) }
}

export async function copy(core: PassCore, text: string): Promise<void> {
  core.touch()
  await core.env.writeClipboard(text)
}

export function credFields(item: Item): { user?: Field; pw?: Field } {
  const user = item.fields.find((f) => f.kind !== 'hidden' && /user|e-?mail|login/i.test(f.name))
  const pw = item.fields.find((f) => f.kind === 'hidden' && /pass/i.test(f.name)) ?? item.fields.find((f) => f.kind === 'hidden')
  return { user, pw }
}
export function loginCreds(item: Item): FillData {
  const { user, pw } = credFields(item)
  return { username: user?.value ?? '', password: pw?.value ?? '' }
}

/** Same username + same password: nothing. Same username (or no username match) + new password: update. Else save new. */
export function decideSave(matches: LoginMatch[], username: string, password: string): SaveDecision {
  if (!password) return { kind: 'none' }
  const creds = matches.map((m) => ({ m, c: loginCreds(m.row.item) }))
  if (creds.some((x) => x.c.password === password && (!username || x.c.username === username))) return { kind: 'none' }
  const same = creds.find((x) => x.c.username === username) ?? (!username && creds.length === 1 ? creds[0] : undefined)
  if (same) return { kind: 'update', vaultId: same.m.vaultId, itemId: same.m.row.id, title: same.m.row.item.title }
  return { kind: 'new' }
}
