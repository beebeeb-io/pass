// Items and the browser fill/save logic (used by the background worker for the content script).
import type { PassCore } from './core.ts'
import { DEFAULT_GEN, Locked } from './types.ts'
import type { Field, FillData, GenOptions, Item, ItemRow, LoginMatch, SaveDecision, TotpState } from './types.ts'
import { fillableUrl, hostOf, urlMatches } from '../detect.ts'
import { endSession } from './lock.ts'
import { ensureLive } from './live.ts'
import { asArchived, asFavorite, asPinned, asRestored, asTrashed, mapConflict, normalizeTotp, prepareItem, TRASH_KEEP_MS, withUrl } from '../edit.ts'

/** One promise queue: a second call never enters while one runs; an error does not stall the queue. */
export function createQueue(): <T>(fn: () => Promise<T>) => Promise<T> {
  let tail: Promise<unknown> = Promise.resolve()
  return <T>(fn: () => Promise<T>): Promise<T> => {
    const run = tail.then(fn, fn)
    tail = run.catch(() => undefined)
    return run
  }
}
const queues = new WeakMap<PassCore, ReturnType<typeof createQueue>>()
const sessionGone = (e: unknown): boolean => /^\s*http 401\b|session_ended/i.test(e instanceof Error ? e.message : String(e))

/** A mutating wasm call: serialised per core; a 401 marks the session ended (KV `ended`, no `session`) and drops it so the
 *  lock screen shows its ended view. The unsaved draft is not kept. */
export function serialise<T>(core: PassCore, fn: () => Promise<T>): Promise<T> {
  let q = queues.get(core)
  if (!q) { q = createQueue(); queues.set(core, q) }
  return q(async () => {
    try { return await fn() } catch (e) {
      if (sessionGone(e) && core.session) {
        await endSession(core)
        await core.env.local.set({ ended: { at: Date.now(), reason: 'revoked' } })
        core.dropSession()
      }
      throw e
    }
  })
}

const rowsOf = (r: { items: any[] }): ItemRow[] =>
  r.items.filter((i) => !i.deleted && i.item).map((i) => ({ id: i.id, revision: i.revision, item: i.item as Item }))

// The list per vault, in memory for one unlock (dropped on every lock): after the first full pull a refresh asks only for what
// changed since the revision this list last saw. Stateless pullItems(since), not the session cache's pullChanged: other callers'
// full pulls (sidebar counts, the item view) move that cache's revision on, and a delta from it then misses this list's changes.
type VaultList = { revision: number; rows: Map<string, ItemRow> }
const lists = new WeakMap<PassCore, Map<string, VaultList>>()
function listsOf(core: PassCore): Map<string, VaultList> {
  let m = lists.get(core)
  if (!m) { m = new Map(); lists.set(core, m); core.onLock(() => lists.delete(core)) }
  return m
}

/** Not core.s(): a list refresh (also one a socket event started) is not user activity, so it must not push the auto-lock out. */
export async function items(core: PassCore, vaultId: string): Promise<ItemRow[]> {
  const s = core.session ?? core.s() // no session: s() throws Locked
  if (core.session && !s.isUnlocked()) throw new Locked()
  const cache = typeof core.onLock === 'function' ? listsOf(core) : undefined // a bare core (tests) keeps no list
  ensureLive(core, () => [...(cache?.keys() ?? [])])
  const have = cache?.get(vaultId)
  const r = await serialise(core, () => s.pullItems(vaultId, have?.revision ?? 0)) // behind the queue: recordUse holds &mut on the wasm object
  if (!have) {
    const rows = rowsOf(r)
    if (cache && core.session === s) cache.set(vaultId, { revision: r.revision ?? 0, rows: new Map(rows.map((x) => [x.id, x])) })
    return rows
  }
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
  try { return await serialise(core, () => core.s().saveItem(vaultId, itemId, item, baseRevision)) } catch (e) { throw mapConflict(e) }
}
export async function createItem(core: PassCore, vaultId: string, draft: Item): Promise<string> {
  const item = prepareItem(draft)
  await checkTotp(core, item)
  const id = crypto.randomUUID()
  await serialise(core, () => core.s().saveItem(vaultId, id, item, 0))
  return id
}
export async function deleteItem(core: PassCore, vaultId: string, itemId: string, baseRevision: number): Promise<void> {
  try { await serialise(core, () => core.s().deleteItem(vaultId, itemId, baseRevision)) } catch (e) { throw mapConflict(e) }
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
  try { return await serialise(core, () => core.s().saveItem(vaultId, row.id, next, row.revision)) } catch (e) { throw mapConflict(e) }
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
  await serialise(core, () => s.moveItem!(from, to, itemId))
}

/** Deletes the trashed items of a vault that were trashed before `Date.now() - olderThanMs` (default 30 days); resolves to the count. */
export async function purgeTrash(core: PassCore, vaultId: string, olderThanMs: number = TRASH_KEEP_MS): Promise<number> {
  const cut = Date.now() - olderThanMs
  let n = 0
  for (const row of await items(core, vaultId)) {
    if (row.item.trashed && row.item.trashed <= cut) { await core.s().deleteItem(vaultId, row.id, row.revision); n++ }
  }
  return n
}

// ---- browser fill / save ----

/** Logins whose saved website matches the page, across all vaults. Locked → throws Locked. */
export async function matches(core: PassCore, pageUrl: string): Promise<LoginMatch[]> {
  if (!fillableUrl(pageUrl)) return []
  const out: LoginMatch[] = []
  for (const v of (await serialise(core, () => core.s().listVaults())) as { id: string }[]) {
    for (const row of await items(core, v.id)) {
      if (row.item.type === 'login' && row.item.urls.some((u) => urlMatches(u, pageUrl))) out.push({ vaultId: v.id, row })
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
  return (await items(core, vaultId)).filter((r) => r.id === itemId && r.item.type === 'login').map((row) => ({ vaultId, row }))[0]
}
/** After filling a login from another site: remember this site on the item and push. */
export async function addSiteTo(core: PassCore, pageUrl: string, vaultId: string, itemId: string): Promise<void> {
  const m = await findLogin(core, vaultId, itemId)
  if (!m) throw new Error('that login no longer exists')
  const next = withUrl(m.row.item, new URL(pageUrl).origin)
  if (next === m.row.item) return
  try { await core.s().saveItem(vaultId, itemId, next, m.row.revision) } catch (e) { throw mapConflict(e) }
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
  await core.s().saveItem(vault.id, crypto.randomUUID(), item, 0)
}

export async function updatePassword(core: PassCore, pageUrl: string, vaultId: string, itemId: string, password: string): Promise<void> {
  const m = (await matches(core, pageUrl)).find((x) => x.vaultId === vaultId && x.row.id === itemId)
  if (!m) throw new Error('no matching login for this site')
  const item: Item = { ...m.row.item, updated: Date.now(),
    fields: m.row.item.fields.map((f) => (f.id === credFields(m.row.item).pw?.id ? { ...f, value: password } : f)) }
  await core.s().saveItem(vaultId, itemId, item, m.row.revision)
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
