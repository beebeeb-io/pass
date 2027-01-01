import { filterItems, groupByLetter, viewOf, GROUP_LABEL, recentRows, recentAt, newestUse, usageKey, siteRows, subtitle, groupCode } from '../../../ui/src/list.ts'
import { typeMenu, favTile } from '../../../ui/src/app/ui.ts'
import { travelNow } from '../../../ui/src/app/travel.ts'
import { t } from '../../../ui/src/i18n.ts'
import { iconFor } from '../../../ui/src/app/icons.ts'
import { icon as uiIcon } from '../../../ui/src/app/dom.ts'
import { issueCount } from '../../../ui/src/app/health.ts'
import { plainError } from '../../../ui/src/app/format.ts'
import { listMetrics, windowedList } from '../../../ui/src/app/vlist.ts'
import { ownVault, startVault } from '../../../ui/src/pass.ts'
import { firstCode } from '../../../ui/src/pass/items.ts'
import type { Item, ItemRow, ItemType, UsedMap, Vault } from '../../../ui/src/pass.ts'
import { loadView } from '../popup-state.ts'
import { pass, app, h, icon, iconBtn, totpLive, show, toast, track, scroller, st, armClear, emptyState, errorView, errText, isAuthDead, openVaultTab, settle, canAdd, markReady, mark, isE2E, sinceStart } from './common.ts'
import { render, signOutAsked } from './router.ts'
import { readPlan, freshPlan, openPlans, planLine, noCopy } from './ended.ts'
import { planRefusalIn } from '../../../ui/src/pass/plan-state.ts'
import { sessionEndedScreen } from './auth.ts'
import { itemScreen } from './item.ts'
import { editScreen } from './edit.ts'
import { generatorScreen } from './generator.ts'
import { menuScreen } from './menu.ts'
import { vaultSwitcher, ALL_VAULTS } from './vaults.ts'
import { capCount, recentTag, dayLabel, siteOf } from './format.ts'
import type { PopupView } from '../popup-state.ts'

const VAULT_KEY = 'popup:vault'
const canWrite = (v: Vault) => v.role !== 'viewer'
type Kind = ItemType | 'all' | 'codes' | 'recent'
const LIST_KINDS_HEAD: Kind[] = ['all', 'recent']

/** A row of the windowed list: a section header, or an item (live: with its ItemRow; from the cache: title, type and subtitle only).
 *  d: the site (for its icon); tag: "Added just now" / "Used 12 min ago"; fill: a suggested row with its Fill button. */
type Entry = { k: 'h'; label: string } | { k: 'r'; id: string; title: string; type: string; sub?: string; tag?: string; d?: string; r?: ItemRow; code?: boolean; fill?: boolean; first: boolean; last: boolean }
// Slot heights come from the tokens (listMetrics): a header, a row, and a row that closes a card (the card's gap below it).
const entryHeightOf = (m: { head: number; row: number; gap: number }) => (e: Entry) => (e.k === 'h' ? m.head : e.last ? m.row + m.gap : m.row)
const domainOf = (it: Pick<Item, 'urls'>): string | undefined => { const u = it.urls?.[0]; return u ? siteOf(/^[a-z][a-z0-9+.-]*:/i.test(u) ? u : 'https://' + u) || undefined : undefined }

/** What the popup showed last time (chrome.storage.session: in memory, gone with the browser): titles, types and subtitles
 *  only, never a field value or a secret. It paints at once on the next open and is replaced when the fresh list arrives. */
const LIST_CACHE = 'popup:list'
type ListCache = { account: string; vaults: Vault[]; vaultId: string; kinds: Kind[]; entries: Entry[] }
const sessionStore = () => (chrome.storage as { session?: chrome.storage.StorageArea }).session
export const readListCache = async (): Promise<ListCache | undefined> => {
  try { const c = (await sessionStore()?.get(LIST_CACHE))?.[LIST_CACHE] as ListCache | undefined; return c && Array.isArray(c.entries) && Array.isArray(c.vaults) ? c : undefined } catch { return undefined }
}
export const clearListCache = () => { try { void sessionStore()?.remove(LIST_CACHE)?.catch?.(() => undefined) } catch { /* no session storage */ } }
/** Same, but resolves once it is gone (the next readListCache must not see it). */
export const dropListCache = async () => { try { await sessionStore()?.remove(LIST_CACHE) } catch { /* no session storage */ } }
const pickVault = (vaults: Vault[], savedId: string | undefined) => vaults.find((v) => v.id === savedId) ?? startVault(vaults)
const withRecent = (k: Kind[]): Kind[] => (k.includes('recent') ? k : [...LIST_KINDS_HEAD, ...k.filter((x) => x !== 'all')])

/** Lock, and what the popup kept of the list goes with it. */
const lockIt = async () => { await dropListCache(); await pass.lock(); await dropListCache(); await render() }

/** A page without a vault (PE-27): it has no bar, so Lock and Sign out stand under its button. */
function noVault(ic: string, title: string, body: string, ...act: Node[]): HTMLElement {
  const link = (label: string, on: () => void) => h('button', { class: 'link', type: 'button', style: 'margin-top: 0', onclick: on }, label)
  return h('div', { class: 'no-copy no-vault' }, emptyState(ic, title, body, ...act,
    h('div', { style: 'display: flex; justify-content: center; gap: 20px; margin-top: 16px' }, link('Lock', () => void lockIt()), link('Sign out', () => void signOutAsked()))))
}

const AGAIN_MS = 1500
let misses = 0
/** The list could not be read. Right after a browser start the worker or the network can still be waking: once more after a moment,
 *  and only the second time the page says so. */
async function cannotLoad(msg: string): Promise<void> {
  if (misses++) return show(errorView(msg))
  const here = app.firstElementChild
  await new Promise((ok) => setTimeout(ok, AGAIN_MS))
  if (app.firstElementChild === here) await render() // else the person went on to another screen
}
/** "Cannot load your vault" goes away by itself when a try works. The question is a quiet one (it never counts as the person being
 *  there); only its answer draws the list again, a few times at most while the list itself keeps failing. */
const SELF_TRIES = 5
let healing = false
async function healError(): Promise<void> {
  if (healing || !app?.querySelector?.('.error-view')) return
  healing = true
  try {
    const s = await pass.state()
    if (s === 'unlocked') {
      if (misses > SELF_TRIES) return
      await pass.emergencyList(true)
    }
    if (app.querySelector('.error-view')) await render()
  } catch { /* asked again */ } finally { healing = false }
}

/** Keys of the home screen, set once per page. */
export function installHome() {
  misses = 0
  setInterval(() => void healError(), 4000)
  // "/" focuses the search, as the box says.
  document.addEventListener?.('keydown', (e) => {
    const t = e.target as HTMLElement | null
    if (e.key !== '/' || /^(input|textarea|select)$/i.test(t?.tagName ?? '')) return
    const s = app.querySelector?.('input[type=search]') as HTMLInputElement | null
    if (s) { e.preventDefault(); s.focus() }
  })
}

/** `early`: the list cache was read before the worker has said anything. The popup paints it at once and only then asks the worker whether
 *  it is still unlocked for the same account (a busy or waking worker can take 500 ms to answer even "state"); if not, the cache is dropped and render() starts over. */
type Settled<T> = { ok: true; v: T } | { ok: false; e: unknown }
export type Early = { cache: ListCache; state: Promise<Settled<string>>; email: Promise<Settled<string>> }
export async function vaultScreen(early?: Early) {
  const entryHeight = entryHeightOf(listMetrics())
  const account = early ? early.cache.account : await pass.email().catch(() => '')
  mark('email')
  const savedP = chrome.storage.local.get(VAULT_KEY).then((o) => o[VAULT_KEY] as string | undefined).catch(() => undefined)
  const tabP = (async () => { try { return (await chrome.tabs.query({ active: true, currentWindow: true }))[0]?.url ?? '' } catch { return '' /* no tab access */ } })()
  const vaultsP = settle(pass.vaults())
  const [saved0, cachedAll, view] = await Promise.all([savedP, early ? early.cache : readListCache(), loadView(account)])
  // The list opens on the vault that was picked; an item or a form that was open, on its own.
  const saved = view && view.screen !== 'list' ? view.vaultId ?? saved0 : saved0
  st.vAccount = account
  if (view) { st.vType = view.type; st.vQ = view.q ?? ''; st.vScroll = view.scroll ?? 0 }
  mark('cache')
  const cached = cachedAll && cachedAll.account === account ? cachedAll : undefined
  // Start the vault's items and last uses now, on the vault shown last time; used when the fresh vault list agrees.
  const guess = saved === ALL_VAULTS ? undefined : cached && pickVault(cached.vaults, saved)
  const spec = guess && guess.id === cached!.vaultId ? { id: guess.id, items: settle(pass.items(guess.id)), used: settle(pass.lastUsed(guess.id)) } : undefined

  let vaults: Vault[] = cached?.vaults ?? []
  st.vaults = vaults
  let vault: Vault | undefined = guess
  let allMode = saved === ALL_VAULTS
  let rows: ItemRow[] | undefined
  let vaultOf = new Map<string, string>()
  let stale: Entry[] | undefined = spec ? cached!.entries : undefined
  let used: UsedMap = {}
  let here: ItemRow[] = []
  let host = ''
  let healthN = 0
  let kinds: Kind[] = withRecent(cached?.kinds ?? ['all'])
  let type: Kind = (view?.type as Kind | undefined) ?? 'all'
  let q = view?.q ?? ''
  let restoring = view && view.screen !== 'list' ? view : undefined
  let mounted = false
  let freshDone!: () => void
  const fresh = new Promise<void>((r) => { freshDone = r })

  const vidOf = (r: ItemRow) => vaultOf.get(r.id) ?? vault!.id
  const open = (r: ItemRow) => itemScreen(vidOf(r), r, showList)
  const pick = async (e: Entry & { k: 'r' }) => {
    if (e.r) return open(e.r)
    await fresh // a row painted from the cache: the real item arrives with the fresh list
    const r = rows?.find((x) => x.id === e.id)
    if (r) open(r)
  }
  const chips = h('div', { class: 'chips' })
  const list = h('div', { class: 'list' })
  const foot = h('p', { class: 'sub', role: 'status', hidden: '', style: 'padding: 8px 12px 12px' })
  const search = h('input', { type: 'search', placeholder: 'Search', 'aria-label': 'Search Pass', ...(q ? { value: q } : {}) })
  const chipLabel = (t: Kind) => (t === 'all' ? 'All' : t === 'recent' ? 'Recent' : t === 'codes' ? 'Codes' : GROUP_LABEL[t])
  const setPlaceholder = () => search.setAttribute('placeholder', rows ? `Search ${rows.length.toLocaleString('en-US')} items` : 'Search')
  const drawChips = () => {
    if (!kinds.includes(type)) type = 'all' // a saved chip whose kind is gone
    chips.replaceChildren(...kinds.map((t) =>
      h('button', { class: 'chip' + (type === t ? ' on' : ''), onclick: () => { type = t; st.vType = t; st.vScroll = 0; drawChips(); redraw(); try { scroller()!.scrollTop = 0 } catch { /* no scroller */ } track('list') } }, chipLabel(t))))
  }
  const quickCopy = async (r: ItemRow) => {
    const secret = firstCode(r.item)
    try { if (!secret) return toast('Could not copy'); const s = await pass.totp(secret); await navigator.clipboard.writeText(s.code); armClear(s.code); await pass.touch(); void pass.recordUse(vidOf(r), r.id, usageKey(r.item), Date.now()); toast('Code copied') }
    catch { toast('Could not copy') }
  }
  const fillRow = async (e: Entry & { k: 'r' }) => {
    try {
      const t = await pass.pickTarget?.()
      if (!t || !pass.fillPick) return toast('Could not fill')
      await pass.fillPick(e.r ? vidOf(e.r) : vault!.id, e.id, t.host)
      toast('Filled'); try { if (!location.hash) window.close() } catch { /* a test */ }
    } catch (err) { toast(plainError(err)) }
  }
  const rowEl = (e: Entry & { k: 'r' }) => {
    const r = e.r, secret = r ? firstCode(r.item) : undefined, code = !!(e.code && secret)
    const cls = 'row vl-r' + (e.code ? ' quick' : '') + (e.first ? ' first' : '') + (e.last ? ' last' : '')
    const d = e.d ?? (r ? domainOf(r.item) : undefined)
    const sub = code ? totpLive(secret!, (c) => h('span', { class: 's code' }, groupCode(c)))
      : h('span', { class: 's' + (e.tag === 'Added just now' ? ' new' : '') }, e.tag ?? (r ? subtitle(r.item) : e.sub ?? ''))
    const kids: Node[] = [favTile({ title: e.title, type: e.type as ItemType }, 40, d ? iconFor(d) : undefined), h('span', { class: 'txt' }, h('span', { class: 't' }, e.title), sub)]
    if (code) kids.push(totpLive(secret!, (_c, rg) => rg), icon('copy', 15))
    if (e.fill) {
      const b = h('button', { class: 'fill-btn', type: 'button', title: `Fill ${e.title}`, onclick: (ev: Event) => { ev.stopPropagation(); void fillRow(e) } }, icon('zap', 14), 'Fill')
      const row = h('div', { class: cls + ' suggest', role: 'button', tabindex: '0', onclick: () => void pick(e), onkeydown: (ev: KeyboardEvent) => { if (ev.key === 'Enter' && ev.target === row) void pick(e) } }, ...kids, b)
      return row
    }
    return h('button', { class: cls, title: e.code ? 'Copy code' : '', onclick: () => (code ? void quickCopy(r!) : void pick(e)) }, ...kids)
  }
  const headEl = (label: string) => h('div', { class: 'letter' }, label)
  const mkList = () => windowedList<Entry>({ rows: [], height: entryHeight, render: (e) => (e.k === 'h' ? headEl(e.label) : rowEl(e)) })
  let wl = mkList()

  const grp = (label: string, rs: ItemRow[], o: { code?: boolean; fill?: boolean; tags?: boolean; withUsed?: boolean } = {}): Entry[] => {
    const now = Date.now()
    return [{ k: 'h', label }, ...rs.map((r, i): Entry => ({ k: 'r', id: r.id, title: r.item.title, type: r.item.type, r, code: o.code, fill: o.fill, d: domainOf(r.item),
      tag: o.tags ? recentTag(r.item.created || 0, newestUse(used[r.id]), !!o.withUsed, now) : undefined, first: i === 0, last: i === rs.length - 1 }))]
  }
  /** The list for the current chip and query; rows are drawn only when they scroll into view. */
  const entriesFor = (all: ItemRow[], ty: Kind, query: string): Entry[] => {
    const shown = filterItems(all, ty === 'codes' || ty === 'recent' ? 'all' : ty, query).filter((r) => ty !== 'codes' || !!firstCode(r.item))
    if (ty === 'codes') return shown.length ? grp('One-time codes', shown, { code: true }) : []
    if (ty === 'recent') {
      const byDay = new Map<string, ItemRow[]>()
      for (const r of recentRows(shown, used, 50)) { const l = dayLabel(recentAt(r, used)); byDay.set(l, [...(byDay.get(l) ?? []), r]) }
      return [...byDay].flatMap(([l, rs]) => grp(l, rs, { tags: true, withUsed: true }))
    }
    // Only unfiltered "All": this site's matches, then Recent, above the full list.
    const pre: Entry[] = []
    if (ty === 'all' && !query.trim()) {
      const byId = new Map(shown.map((r) => [r.id, r]))
      const hereShown = here.map((x) => byId.get(x.id)).filter((r): r is ItemRow => !!r) // in the order of siteRows: this page, this host, the rest of the site
      if (hereShown.length) pre.push(...grp(`Suggested for ${host || 'this site'}`, hereShown, { fill: true }))
      const rec = recentRows(shown, used, 5).filter((r) => !hereShown.some((x) => x.id === r.id))
      if (rec.length) pre.push(...grp('Recent', rec, { tags: true }))
    }
    // All: logins by letter, then Cards / Identities / Notes as their own sections. A single kind: by letter.
    // A query shows one ranked list (title/host/username first), not letter groups.
    const sections: [string, ItemRow[]][] = query.trim() ? (shown.length ? [['Best matches', shown]] : [])
      : ty === 'all'
      ? (Object.keys(GROUP_LABEL) as ItemType[]).flatMap((k) => {
          const rs = shown.filter((r) => r.item.type === k)
          return !rs.length ? [] : k === 'login' ? groupByLetter(rs) : [[GROUP_LABEL[k], rs] as [string, ItemRow[]]]
        })
      : groupByLetter(shown)
    return [...pre, ...sections.flatMap(([l, rs]) => grp(l, rs))]
  }
  const pickAndGo = async (id: string) => {
    st.vVault = id === ALL_VAULTS ? ALL_VAULTS : id; st.vScroll = 0; track('list', id)
    await chrome.storage.local.set({ [VAULT_KEY]: id }); await render()
  }
  /** Where a new item goes: the vault of the list when it is an own one or the person picked it, else an own one. '' when there is none: the form asks. */
  const into = (): string => vault!.role === 'owner' || (!allMode && saved0 === vault!.id) ? vault!.id : ownVault(vaults)?.id ?? ''
  const newItem = (k: ItemType | 'generator' | 'import') => {
    if (k === 'generator') return generatorScreen(showList)
    if (k === 'import') return openVaultTab()
    editScreen(into(), undefined, k, showList)
  }
  const up = (n: HTMLElement) => { n.style.marginTop = '-25px'; return n }
  function redraw() {
    if (!mounted) return
    const es = rows ? entriesFor(rows, type, q) : stale
    if (!es) return
    if (!es.length && !rows) return list.replaceChildren() // painted from an empty cache: the fresh list decides between empty and no match
    if (!es.length) return list.replaceChildren(rows!.length
      ? emptyState('search', `Nothing matches “${q.trim()}”`, 'Check the spelling, or search in every vault.',
          ...(allMode ? [] : [h('button', { class: 'alt', onclick: () => void pickAndGo(ALL_VAULTS) }, 'Search all vaults')]),
          h('button', { class: 'link', onclick: () => { q = ''; search.value = ''; st.vQ = ''; redraw(); track('list') } }, 'Clear search'))
      : up(emptyState('lock', 'Your vault is empty', canAdd() ? 'Add a login, or bring your passwords over from another manager.' : '',
          ...(canWrite(vault!) && canAdd() ? [h('button', { class: 'primary big', onclick: () => editScreen(into(), undefined, 'login', showList) }, icon('plus', 16), 'Add a login')] : []),
          ...(canAdd() ? [h('button', { class: 'alt', style: 'height: 44px; min-height: 44px', onclick: () => openVaultTab() }, 'Import from another manager')] : []))))
    wl.update(es)
    if (wl.el.parentNode !== list) list.replaceChildren(wl.el)
  }
  search.addEventListener('input', () => { q = search.value; st.vQ = q; redraw(); track('list') })

  const hb = h('button', { class: 'ib hb', type: 'button', title: 'Menu', 'aria-label': 'Menu', 'aria-haspopup': 'menu', onclick: () => menuScreen(hb, { account, health: healthN }) }, icon('menu', 18), h('span', { class: 'dot-red', hidden: '' }))
  const vn = h('span', { class: 'vn' })
  const drawVn = () => vn.replaceChildren(allMode ? 'All vaults' : vault?.name ?? '')
  const vaultBtn = h('button', { class: 'vault-btn', type: 'button', 'aria-haspopup': 'menu', onclick: () => {
    vaultSwitcher(vaultBtn, { vaults, current: allMode ? ALL_VAULTS : vault!.id, counts: rows && !allMode ? { [vault!.id]: rows.length } : {}, onPick: (id) => void pickAndGo(id) })
  } }, vn, icon('chev', 14))
  const lockNow = () => h('button', { class: 'ib sq', type: 'button', title: 'Lock', 'aria-label': 'Lock', onclick: () => void lockIt() }, icon('lock', 18))
  const plus = h('button', { class: 'plus-btn', type: 'button', title: 'New', 'aria-label': 'New item', 'aria-haspopup': 'menu', onclick: () => typeMenu(plus, newItem) }, icon('plus', 20))
  const top = () => h('div', { class: 'bar' }, hb, vaultBtn, h('span', { class: 'bar-r' }, lockNow(), ...(vault && canWrite(vault) && canAdd() ? [plus] : [])))
  function showList() {
    st.onEsc = undefined
    // a new .screen each time, so the windowed list is made again for its scroll container
    wl = mkList()
    list.replaceChildren()
    mounted = true
    setPlaceholder(); drawVn()
    show(top(), h('div', { class: 'search' }, icon('search', 18), search, h('kbd', { class: 'slash' }, '/')), chips, ...planLine(), list, foot)
    search.value = q
    drawChips(); redraw()
    if (st.vScroll) try { scroller()!.scrollTop = st.vScroll } catch { /* no scroller */ }
    track('list', allMode ? ALL_VAULTS : vault!.id)
  }
  const sameFrame = (a: Vault[], b: Vault[]) => a.length === b.length && a.every((v, i) => v.id === b[i]!.id && v.name === b[i]!.name && v.role === b[i]!.role)
  const dotOn = () => { const d = hb.querySelector?.('.dot-red'); if (healthN) d?.removeAttribute('hidden') }

  if (spec && !restoring) { showList(); markReady(); mark('painted') } // the frame and the last list, before anything has been asked of the network
  else if (!early) { // nothing cached: the frame and quiet placeholders at once, the list arrives after
    show(h('div', { class: 'bar' }, h('span', { class: 'ib hb' }, icon('menu', 18)), h('span', { class: 'vault-btn' }, h('span', { class: 'vn' }, vault?.name ?? 'Personal'), icon('chev', 14)), h('span', { class: 'bar-r' }, h('span', { class: 'ib sq' }, icon('lock', 18)), ...(canAdd() ? [h('span', { class: 'plus-btn' }, icon('plus', 20))] : []))),
      h('div', { class: 'search' }, icon('search', 18), h('span', { class: 'ph' }, 'Search')), h('div', { class: 'chips' }, h('span', { class: 'chip on' }, 'All')),
      h('div', { class: 'letter' }, 'Recent'),
      h('div', { class: 'skeleton', 'aria-hidden': 'true' }, ...[0, 1, 2, 3, 4, 5].map(() => h('div', { class: 'sk-row' }, h('span', { class: 'sk-tile' }), h('span', { class: 'sk-lines' }, h('i', {}), h('i', { class: 's' }))))))
  }

  if (early) { // painted (or not) from the cache: now the worker's word on it
    const [s, em] = await Promise.all([early.state, early.email])
    if (!s.ok || s.v !== 'unlocked' || !em.ok || em.v !== account) { await dropListCache(); return render() }
  }
  const vr = await vaultsP
  if (!vr.ok) {
    if (isAuthDead(vr.e)) return sessionEndedScreen()
    await readPlan()
    if (st.plan === 'offline' || planRefusalIn((vr.e as Error).message)) return show(noCopy())
    return cannotLoad((vr.e as Error).message)
  }
  if (!vr.v.length) {
    misses = 0
    // These questions take a moment: a lock, or a screen the person went to meanwhile, stays.
    const was = app.firstElementChild
    const showHere = (el: HTMLElement) => { if (app.firstElementChild === was) show(el) }
    await freshPlan()
    if (st.plan === 'offline') return showHere(noCopy())
    // Travel mode hides vaults: then there may be some, and a new one is not offered.
    const travel = await travelNow(pass)
    if (travel) return showHere(noVault('lock', t('vaults.travel.title'), t('vaults.travel.body'),
      h('button', { class: 'primary big', onclick: () => openVaultTab() }, t('vaults.travel.off'))))
    if (travel === undefined) return showHere(noVault('shield', t('vaults.unchecked.title'), t('vaults.unchecked.body'),
      h('button', { class: 'primary big', onclick: () => void render() }, 'Try again')))
    if (!canAdd()) return showHere(noVault('key', t('plan.start.title'), t('plan.start.body'),
      h('button', { class: 'primary big', onclick: () => openPlans() }, 'Choose a plan')))
    const waiting = await pass.invites(true).catch(() => [])
    // Reading them can finish one that the owner had approved: then there is a vault.
    if ((await pass.vaults().catch(() => [])).length) { if (app.firstElementChild === was) await render(); return }
    return showHere(noVault('key', 'No vaults yet', 'Create your first one in Pass.',
      ...(waiting.length ? [h('div', { class: 'travel-row' }, uiIcon('users', 16), h('span', {}, t('vaults.none.invited')),
        h('button', { class: 'link', type: 'button', onclick: () => openVaultTab() }, t('vaults.none.seeInvite')))] : []),
      h('button', { class: 'primary big', onclick: () => openVaultTab() }, 'Create a vault')))
  }
  const vault0 = pickVault(vr.v, saved === ALL_VAULTS ? undefined : saved)!
  const keepFrame = mounted && vault?.id === vault0.id && sameFrame(vaults, vr.v)
  vaults = st.vaults = vr.v; vault = vault0; st.vVault = allMode ? ALL_VAULTS : vault0.id
  if (allMode && vaults.length < 2) allMode = false
  let ir: Settled<ItemRow[]>
  if (allMode) {
    const each = await Promise.all(vaults.map(async (v) => ({ v, r: await settle(pass.items(v.id)) })))
    const bad = each.find((x) => !x.r.ok)?.['r'] as Settled<ItemRow[]> | undefined
    // A plan that has ended: a vault that cannot be opened here is left out as long as another one opens.
    const ok = bad && st.plan === 'offline' ? each.filter((x) => x.r.ok) : []
    if (bad && ok.length) {
      vaults = st.vaults = ok.map((x) => x.v)
      vault = pickVault(vaults, vault?.id)!
      vaultOf = new Map<string, string>()
      ir = { ok: true, v: ok.flatMap((x) => (x.r as { v: ItemRow[] }).v.map((row) => { vaultOf.set(row.id, x.v.id); return row })) }
    } else ir = bad ?? { ok: true, v: each.flatMap((x) => (x.r as { v: ItemRow[] }).v.map((row) => { vaultOf.set(row.id, x.v.id); return row })) }
  } else ir = spec && spec.id === vault.id ? await spec.items : await settle(pass.items(vault.id))
  if (!ir.ok) {
    if (isAuthDead(ir.e)) return sessionEndedScreen()
    await readPlan()
    if (st.plan === 'offline' || planRefusalIn((ir.e as Error).message)) return show(...(vaults.length > 1 ? [top()] : []), noCopy())
    return cannotLoad((ir.e as Error).message)
  }
  misses = 0
  rows = ir.v.filter((r) => viewOf(r.item) === 'active')
  if (allMode) {
    const us = await Promise.all(vaults.map((v) => settle(pass.lastUsed(v.id))))
    used = Object.assign({}, ...us.map((u) => (u.ok ? u.v : {})))
  } else {
    const ur = spec && spec.id === vault.id ? await spec.used : await settle(pass.lastUsed(vault.id))
    used = ur.ok ? ur.v : {}
  }
  const tabUrl = await tabP
  here = tabUrl ? siteRows(rows, tabUrl) : []
  host = siteOf(tabUrl)
  const hasCodes = rows.some((r) => !!firstCode(r.item))
  kinds = [...LIST_KINDS_HEAD, ...(Object.keys(GROUP_LABEL) as ItemType[]).filter((t) => rows!.some((r) => r.item.type === t)), ...(hasCodes ? ['codes' as const] : [])]
  stale = undefined
  if (keepFrame) { q = search.value; setPlaceholder(); drawChips(); redraw() } else showList()
  void Promise.all((allMode ? vaults : [vault!]).map((v) => Promise.resolve(pass.unread?.(v.id)).catch(() => 0))).then((ns) => {
    const n = ns.reduce<number>((a, b) => a + (b ?? 0), 0)
    foot.textContent = n ? t(n === 1 ? 'itemlist.unread1' : 'itemlist.unread', { n: String(n) }) : ''
    if (n) foot.removeAttribute('hidden'); else foot.setAttribute('hidden', '')
  })
  markReady()
  // Reopened on an item, the generator or a new-item form: back there; an item that is gone falls back to the list.
  const v = restoring
  restoring = undefined
  if (v && (v.vaultId === vault.id || allMode)) {
    const r = v.itemId ? rows.find((x) => x.id === v.itemId) : undefined
    // Behind an item of another vault than the picked one is the list that was picked.
    const picked = saved0 === ALL_VAULTS ? ALL_VAULTS : pickVault(vaults, saved0)!.id
    const back = picked === (allMode ? ALL_VAULTS : vault.id) ? showList : () => { track('list', picked); void render() }
    if ((v.screen === 'item' || v.screen === 'edit') && r) itemScreen(vidOf(r), r, back)
    else if (v.screen === 'new') editScreen(into(), undefined, 'login', back)
    else if (v.screen === 'generator') generatorScreen(showList)
  }
  freshDone()
  // After the list is up: the password-health count, and the cache for the next open.
  setTimeout(() => {
    void pass.healthReport(vaults.map((x) => x.id)).then((rep) => {
      healthN = issueCount(rep)
      if (!healthN) return
      if (isE2E()) document.body.dataset.healthMs = String(sinceStart())
      dotOn()
      hb.setAttribute('title', `Menu, ${capCount(healthN)} password ${healthN === 1 ? 'issue' : 'issues'}`)
    }).catch(() => { /* health is optional in the popup */ })
    if (allMode) return
    try {
      const slim = entriesFor(rows!, 'all', '').map((e): Entry => e.k === 'h' ? e : { k: 'r', id: e.id, title: e.title, type: e.type, sub: e.r ? subtitle(e.r.item) : e.sub, tag: e.tag, d: e.d, fill: e.fill, first: e.first, last: e.last })
      const rec: ListCache = { account, vaults, vaultId: vault!.id, kinds, entries: slim }
      void sessionStore()?.set({ [LIST_CACHE]: rec })?.catch?.(() => undefined)
    } catch { /* no session storage */ }
  }, 0)
}

/** The list screen as a PopupView screen: the router's way in. */
export async function screen(_root: HTMLElement, _v: PopupView): Promise<void> {
  return render()
}
