// The signed-in app (PM-03): sidebar, top bar, list column and detail column, the lock watch and the shared Ctx.
import { addCatalog, t } from '../i18n.ts'
import { filterItems } from '../list.ts'
import type { Item, ItemRow, ItemType, PassApi, PlanInfo, Vault } from '../pass.ts'
import { BROWSER_CLOSE_MIN, errMessage, mayWrite, onVaultChanged, startVault } from '../pass.ts'
import { accountPanel } from './account.ts'
import { clearClipboardNow } from './clipboard.ts'
import { openCmdk } from './cmdk.ts'
import type { AppOptions, Ctx, ListFilter, Panel } from './ctx.ts'
import { h, icon, lockup, toast } from './dom.ts'
import { logoMark } from '../logo.ts'
import { fmtDate, fmtDay, plainError } from './format.ts'
import { noCopyPage } from './nocopy.ts'
import { noCopyHere, planBanner, planNow, writable } from './plan.ts'
import { avatar, emptyState, menu as openMenu, typeMenu } from './ui.ts'
import { editPanel, typing as itemTyping } from './editor.ts'
import { emergencyPanel } from './emergency.ts'
import { exportPanel } from './export.ts'
import { generatorPanel } from './generator.ts'
import { healthPanel, onHealthCount, sideHealthCount } from './health.ts'
import { historyPanel } from './history.ts'
import { importPanel } from './import.ts'
import { appsCard, onComputer } from './apps-card.ts'
import { itemPanel, revealed } from './item.ts'
import { itemList, itemlistPanel } from './itemlist.ts'
import { disposeKeyEntry, hideKeyEntry } from './key-entry.ts'
import { approvePanel } from './link.ts'
import { sendPanel } from './send.ts'
import { openKeyEntry } from './key-entry.ts'
import { askSignOut, signingOut } from './signout.ts'
import { applyTheme, settingsPanel } from './settings.ts'
import { sharePanel, sharedPanel } from './share.ts'
import { passwordPanel } from './password.ts'
import { travelPanel } from './travel.ts'
import { invalidateCounts, noVaults, vaultNav } from './vaults.ts'

const MAIN: ItemType[] = ['login', 'note', 'ssh', 'card', 'identity', 'passkey']
const MORE: ItemType[] = ['password', 'wifi', 'api_credential', 'passport', 'driver_licence', 'document', 'custom']
const TYPE_ICON: Record<string, string> = {
  login: 'user', note: 'note', ssh: 'terminal', card: 'card', identity: 'identity', passkey: 'passkey', password: 'key',
  wifi: 'wifi', api_credential: 'code', passport: 'identity', driver_licence: 'identity', document: 'file', custom: 'all',
}
const DASH = '\u2013'
addCatalog('en', {
  'shell.theme': 'Switch theme',
  'shell.lock': 'Lock now',
  'shell.vault.pick': 'Choose a vault',
  'shell.vault.add': 'New vault',
  'shell.state.empty.title': 'Your vault is empty',
  'shell.state.empty.body': 'Add your first login, or bring your passwords over from another manager. Everything is encrypted on this device first.',
  'shell.state.empty.add': 'Add a login',
  'shell.state.empty.import': 'Import from another manager',
  'shell.state.error.title': 'Cannot load your vault',
  'shell.state.error.body': 'Beebeeb is not reachable right now. Your items are safe and encrypted on this device.',
  'shell.state.error.retry': 'Try again',
  'shell.state.error.offline': 'Open the offline copy',
  'shell.state.none.title': 'Nothing matches \u201c{q}\u201d',
  'shell.state.none.body': 'Check the spelling, or search in every vault and in the trash.',
  'shell.state.none.all': 'Search all vaults',
  'shell.state.none.clear': 'Clear search',
  'shell.loading': 'Loading your vault',
})

const same = (a: ListFilter, b: ListFilter) => JSON.stringify(a) === JSON.stringify(b)
const live = (r: ItemRow) => !r.item.trashed && !r.item.archived

/** How long the vault stays open, for the bottom of the sidebar. `minutes`: the auto-lock (0: no limit), `idleMs`: since the last press or key. */
export function unlockedText(minutes: number, idleMs: number): string {
  if (!minutes || minutes >= BROWSER_CLOSE_MIN) return t('shell.unlocked')
  const left = Math.max(1, Math.ceil(minutes - idleMs / 60_000))
  if (left >= 2 * 1440) return t('shell.unlockedDays', { n: Math.round(left / 1440) })
  if (left >= 120) return t('shell.unlockedHours', { n: Math.round(left / 60) })
  return t('shell.unlockedLeft', { n: left })
}
/** Asks for a request of a trusted contact again after this long; when the page comes back into view after a minute. */
const ASK_EVERY_MS = 5 * 60_000
const ASK_AGAIN_MS = 60_000

/** Draws the signed-in app into `root`. Resolves to a stop function (clears the lock watch and listeners). */
/** Wraps a navigation so it runs at once, or only after `may()` agrees while `editing()` (an editor with a leave check is open). */
export function leaveGuard<A extends unknown[]>(fn: (...a: A) => void, editing: () => boolean, may: () => Promise<boolean>): (...a: A) => void {
  return (...a) => { if (!editing()) return fn(...a); void may().then((ok) => { if (ok) fn(...a) }) }
}
/** A vault-level change (deleted, member removed, role changed, a new vault): re-read the list. True when the open vault is gone and
 *  another one took its place (the caller then reloads the items). A vault that is simply gone is not a sync error. */
export async function refreshVaults(ctx: Pick<Ctx, 'pass' | 'vaults' | 'vault' | 'sel' | 'filter'>): Promise<boolean> {
  const was = ctx.vault.id
  ctx.vaults = await ctx.pass.vaults()
  const cur = ctx.vaults.find((v) => v.id === was)
  ctx.vault = cur ?? startVault(ctx.vaults) ?? ctx.vault
  if (cur) return false
  ctx.sel = undefined; ctx.filter = {}
  return true
}
export async function vaultApp(root: HTMLElement, pass: PassApi, opts: AppOptions, render: () => Promise<void>): Promise<() => void> {
  const fail = (e: unknown) => plainError(new Error(errMessage((e as Error).message) || (e as Error).message))
  const show = (...n: Node[]) => root.replaceChildren(...n)
  const askEmail = async () => { try { return await pass.email() } catch { return '' } } // footer shows no address
  const askLockMin = async () => { try { return await pass.autoLockMinutes() } catch { return 0 } } // shows "Unlocked"
  const emailP = askEmail(), lockMinP = askLockMin()
  const none = await noCopyHere(pass)
  let vaults: Vault[] = []
  let vaultsErr: unknown
  if (!none) { try { vaults = await pass.vaults() } catch (e) { vaultsErr = e } }
  const ctx: Ctx = {
    pass, opts, vaults, vault: startVault(vaults) ?? ({ id: '', name: '', role: '' } as unknown as Vault), plan: await planNow(pass), rows: [], sel: undefined, filter: {},
    load, reloadVaults, setVault, drawAll, go, select, fail, render, setFilter, back, hold,
    stayChanged: (min) => { lockMin = min; const e = side.querySelector('.acct-left'); if (e) e.textContent = leftText() },
  }
  if (none || (vaultsErr !== undefined && ctx.plan?.state === 'offline')) { show(noCopyPage(ctx)); return () => {} }
  if (vaultsErr !== undefined) {
    show(h('div', { class: 'auth' }, lockup(), h('div', { class: 'error' }, fail(vaultsErr)), h('button', { onclick: () => void render() }, t('shell.retry'))))
    return () => {}
  }
  if (!vaults.length) { show(noVaults(ctx)); return () => {} }

  let stop: (() => void) | undefined
  let ended = false
  let bannerRo: ResizeObserver | undefined
  let panel: Panel = { k: 'item' }
  let listView: ReturnType<typeof itemList> | undefined
  let view: 'list' | 'detail' = 'list'
  let navOpen = false
  let loadErr = ''
  let unreadHere = 0 // live items of this vault that this version can't read, asked only when no other is there
  let online = true
  let synced = 0
  // Emergency request banner (M2): grants where I am the grantor and someone asked. Closing it counts for that one request, until the next unlock.
  let asked: { id: string; key: string; email: string; opens: number }[] = []
  const askedClosed = new Set<string>()
  let askedAt = 0 // the last time the server was asked, always quietly: it never counts as activity
  let shown: { id: string; revision: number } | undefined // the item in the detail column, as it was drawn
  let drawn: Panel | undefined // the panel in the detail column
  let email = ''
  let menu: 'none' | 'account' = 'none'
  let loaded = false // the first read of the vault is back: until then the page shows its shape with placeholders (frame 42)
  let offlineCopy = false // "Open the offline copy" on the could-not-load state: show the page with what is on this device
  let lockMin = 0 // the auto-lock minutes (0 = never), for "Unlocked, N min left"
  let touchedAt = Date.now()
  const filt = (): ListFilter => ctx.filter ?? {}

  // While locked (auto-lock, popup Lock, sign-out, a lock in another tab) drop every decrypted row and show the lock or
  // auth screen; touch() only while unlocked, so a page that shows nothing never keeps the session alive.
  const idle = () => { touchedAt = Date.now(); void pass.touch(); readVaultsSoon() }
  let busy = false
  const watch = async () => {
    if (busy) return
    busy = true
    try {
      let s: string
      try { s = await pass.state() } catch { return }
      if (s === 'unlocked') { if (Date.now() - askedAt >= ASK_EVERY_MS) void emergencyAsk(); return void status() }
      asked = []
      stop?.(); snaps.clear(); ctx.rows = []; ctx.sel = undefined; revealed.clear(); ctx.filter = {}
      await clearClipboardNow()
      await render()
    } finally { busy = false }
  }
  // Offline banner state (PM-03e): read-only while the server cannot be reached. The plan's state is read along with it (no request).
  async function status() {
    const p = await planNow(pass)
    if (p !== undefined && (p?.state !== ctx.plan?.state || (p?.syncEndsAt ?? null) !== (ctx.plan?.syncEndsAt ?? null))) planChanged(p)
    let on = true, at = synced
    try { on = await pass.online(); at = await pass.lastSynced() } catch { return }
    if (on === online && at === synced) return
    online = on; synced = at
    drawBanners(); drawTop()
  }
  /** The plan's state changed while the app is open: redraw the shell; a page that shows the plan's text is redrawn whole. */
  function planChanged(p: PlanInfo | null) {
    const was = writable(ctx)
    ctx.plan = p
    const now = writable(ctx)
    drawSide(); drawTop(); drawBanners(); drawState()
    if (panel.k === 'item' || panel.k === 'health' || panel.k === 'generator') { drawList(); drawDetail() }
    if (!was && now) void reloadVaults().then(load).then(() => { drawSide(); drawList() }).catch(() => undefined)
  }

  async function emergencyAsk() {
    askedAt = Date.now()
    let list: Awaited<ReturnType<PassApi['emergencyList']>>
    try { list = await pass.emergencyList(true) } catch { return }
    if (ended) return
    const DAY = 86_400_000
    const next = list.filter((g) => g.direction === 'grantor' && g.state === 'requested')
      .map((g) => ({ id: g.id, key: `${g.id}:${g.requestedAt ?? ''}`, email: g.email, opens: g.releaseAt ?? (g.waitStartedAt ?? g.requestedAt ?? Date.now()) + g.waitDays * DAY }))
    if (JSON.stringify(next) === JSON.stringify(asked)) return
    asked = next; drawBanners()
  }

  const askUnread = async (id: string) => { const n = ctx.rows.some(live) ? 0 : (await pass.unread?.(id).catch(() => 0)) ?? 0; if (id === ctx.vault.id) unreadHere = n }
  async function load() {
    const want = ctx.vault.id
    try {
      const rows = await pass.items(want)
      if (want !== ctx.vault.id) return // the vault was switched while this read was out: its rows are not this list's
      ctx.rows = rows; loadErr = ''
      await askUnread(want)
      if (want !== ctx.vault.id) return
    } catch (e) {
      if (want !== ctx.vault.id) return
      if (/locked/i.test((e as Error).message)) return void render()
      if (await noCopyHere(pass)) { stop?.(); return void render() }
      loadErr = fail(e)
      // the vault may simply be gone (deleted, member removed): re-read the list, and show no sync error for that
      try {
        if (await refreshVaults(ctx)) {
          ctx.rows = [] // they were of the vault that is gone
          if (!ctx.vaults.length && panel.k !== 'edit') { stop?.(); return void render() } // the only one: the page for no vaults
          try { ctx.rows = await pass.items(ctx.vault.id); loadErr = ''; await askUnread(ctx.vault.id) } finally { if (loaded && panel.k === 'item') drawAll() } // so was the open item
        } else if (!ctx.vaults.some((v) => v.id === ctx.vault.id)) loadErr = ''
      } catch { /* keeps the error */ }
    }
    if (ctx.sel && !ctx.rows.some((r) => r.id === ctx.sel)) ctx.sel = undefined
    if (loaded && panel.k === 'item') itemAgain()
    // every item mutation reloads through here: other vaults' counts are stale (a move changes two), and the sidebar redraws
    invalidateCounts()
    if (sideReady && loaded) drawSide()
    // After a save: "Saved" has had its time by then.
    void pass.missedShares?.().then((on) => { if (on) setTimeout(() => { if (!ended) toast(t('shell.shares.behind'), 6000) }, 1500) }, () => undefined)
  }
  async function reloadVaults() {
    ctx.vaults = await pass.vaults()
    ctx.vault = ctx.vaults.find((v) => v.id === ctx.vault.id) ?? startVault(ctx.vaults) ?? ctx.vault
  }
  /** The open item after a load: drawn again when it was saved elsewhere or is gone; on a phone width a gone item goes back to the list. */
  function itemAgain() {
    if (!shown) return
    const now = current()
    if (now && now.id === shown.id && now.revision === shown.revision) return
    if (!now && view === 'detail' && mobile?.matches) { setView('list'); record('replace') }
    drawDetail()
  }
  // Another device changed a vault (its name, a role, a new or a deleted one): the vaults are read again, once per burst. The rows of
  // the open vault are the list's own (itemlist.ts). Reading counts as activity, so with nobody there it waits for the next press, key
  // or look at the page once half of the auto-lock time has gone by: changes made elsewhere never keep this one open.
  let vaultsBehind = false
  let vaultsTimer: ReturnType<typeof setTimeout> | undefined
  const nobody = () => document.visibilityState === 'hidden' || (lockMin > 0 && Date.now() - touchedAt > lockMin * 30_000)
  const unsubVaults = onVaultChanged(() => {
    if (!root.isConnected) return unsubVaults()
    vaultsBehind = true
    readVaultsSoon()
  })
  function readVaultsSoon() {
    if (!vaultsBehind || vaultsTimer || nobody()) return
    vaultsTimer = setTimeout(async () => {
      try { lockMin = await pass.autoLockMinutes() } catch { /* the time known here */ } // another tab or the popup may have changed it
      vaultsTimer = undefined
      if (ended || nobody()) return
      vaultsBehind = false
      void readVaults().catch(() => undefined)
    }, 300)
  }
  async function readVaults() {
    const face = () => JSON.stringify(ctx.vaults.map((v) => [v.id, v.name, v.role, v.icon, v.color]))
    const was = face(), role = ctx.vault.role
    const list = await pass.vaults()
    if (ended) return
    const cur = list.find((v) => v.id === ctx.vault.id)
    if (!cur && panel.k === 'edit') { ctx.vaults = list; return drawSide() } // an open editor keeps its vault: its Save says what happened
    if (!list.length) { stop?.(); return void render() }
    ctx.vaults = list
    ctx.vault = cur ?? startVault(list)!
    if (!cur) {
      ctx.rows = []; ctx.sel = undefined; ctx.filter = {}; search.value = ''
      await load()
      if (ended) return
      if (panel.k === 'item') { setView('list'); return drawAll() }
    } else if (face() === was) return
    drawSide(); drawHead()
    if (panel.k !== 'edit' && (!cur || cur.role !== role)) { drawTop(); drawList(); if (panel.k === 'item') drawDetail() }
  }
  async function setVault(v: Vault, byItself = false) {
    if (!byItself) ctx.picked = v.id; else if (ctx.picked !== v.id) ctx.picked = undefined
    ctx.vault = v; ctx.rows = []; ctx.sel = undefined; ctx.filter = {}; search.value = ''; panel = { k: 'item' }; setView('list'); setNav(false)
    await load(); drawAll(); record('push')
  }
  /** What has been in Trash for 30 days goes for good; the pass layer decides whether it is time. Not while Trash or an import is on screen. */
  async function emptyOldTrash() {
    if (!loaded || filt().trash || panel.k === 'import') return
    try {
      const gone = await pass.emptyOldTrash?.([panel.k === 'edit' ? panel.row?.id : undefined, ctx.sel].filter((x): x is string => !!x)) // what is open stays
      if (!gone?.length || !root.isConnected) return
      await load()
      if (filt().trash) drawList()
    } catch { /* tried again later */ }
  }
  let sideReady = false
  let held = false // a save runs, see hold()

  email = await emailP
  lockMin = await lockMinP
  const side = h('nav', { class: 'side', 'aria-label': t('shell.nav.label') })
  const banners = h('div', { class: 'banners' })
  const listHost = h('div', { class: 'listhost' })
  const listCol = h('section', { class: 'listcol', 'aria-label': t('shell.items.label') }, listHost)
  const detail = h('main', { class: 'detail' })
  const search = h('input', { type: 'search', placeholder: t('shell.search'), 'aria-label': t('shell.search.aria') })
  search.addEventListener('input', () => {
    if (panel.k !== 'edit') return setFilter({ ...filt(), q: search.value || undefined })
    void mayLeaveOnce().then((ok) => { if (ok) setFilter({ ...filt(), q: search.value || undefined }); else search.value = filt().q ?? '' })
  })
  search.addEventListener('click', (e) => { const k = search.parentElement?.querySelector('.kbd')?.getBoundingClientRect(); if (k && e.clientX >= k.left && e.clientX <= k.right) openCmdk(cmdkCtx()) }) // the kbd chip opens the palette
  const top = h('header', { class: 'topbar' })
  // Mobile list header (PI-03): title naming the view like the sidebar does, a "<vault> · N items" line, a plural-aware search placeholder.
  const mTitle = h('h1', { class: 'mtitle-h' })
  const mSub = h('div', { class: 'mtitle-s' })
  const mHead = h('div', { class: 'mtitle' }, mTitle, mSub)
  const mobile = window.matchMedia?.('(max-width: 719px)')
  function drawHead() {
    const f = filt()
    const vname = ctx.vault.name || t('vaults.default')
    const n = visible({ ...f, q: undefined }).length
    const items = (k: number) => `${k} ${k === 1 ? 'item' : 'items'}`
    mTitle.textContent = f.trash ? t('shell.trash') : f.archived ? t('shell.archive') : f.favorites ? t('shell.favorites')
      : f.type ? t(`shell.type.${f.type}`) : ctx.vaults.length > 1 && ctx.vault.id !== startVault(ctx.vaults)?.id ? vname : t('shell.all')
    mSub.textContent = `${vname} \u00b7 ${items(n)}`
    const nn = n.toLocaleString('en')
    search.placeholder = !loaded ? t('shell.search') : n === 1 ? t('itemlist.search', { n: nn }).replace(/items$/, 'item') : t('itemlist.search', { n: nn })
  }
  mobile?.addEventListener?.('change', () => drawHead())
  const bigState = h('div', { class: 'bigstate', hidden: true })
  const scrim = h('div', { class: 'scrim', onclick: () => setNav(false) })
  const app = h('div', { class: 'app', 'data-view': view }, side, scrim,
    h('div', { class: 'mainwrap' }, top, banners, bigState, h('div', { class: 'cols' }, listCol, h('div', { class: 'detailcol' }, detail))))
  show(app)
  sideReady = true
  root.addEventListener('pointerdown', idle)
  root.addEventListener('keydown', idle)
  const poll = setInterval(() => void watch(), 1000)
  if (typeof ResizeObserver !== 'undefined') { bannerRo = new ResizeObserver(() => measure()); bannerRo.observe(banners) }
  const onVis = () => {
    if (document.visibilityState !== 'visible') return
    void planNow(pass, true).then(() => status())
    if (Date.now() - askedAt >= ASK_AGAIN_MS) void emergencyAsk()
    readVaultsSoon()
  }
  document.addEventListener('visibilitychange', onVis)
  const leftTimer = setInterval(() => { const e = side.querySelector('.acct-left'); if (e) e.textContent = leftText() }, 20_000)
  const trashTimer = setInterval(() => void emptyOldTrash(), 5 * 60_000)
  // A lock or sign-out in another tab: check right away (the host locks this tab's session on the same message).
  let chan: BroadcastChannel | undefined
  const timers: ReturnType<typeof setTimeout>[] = []
  try {
    chan = new BroadcastChannel('bb-pass')
    chan.onmessage = (ev: MessageEvent) => {
      const m = ev.data as { t?: string } | null
      if (m?.t === 'lock' || m?.t === 'signed-out') for (const ms of [50, 300, 900]) timers.push(setTimeout(() => void watch(), ms))
    }
  } catch { /* no BroadcastChannel: the poll covers it */ }
  document.addEventListener('keydown', onKey)
  document.addEventListener('pointerdown', onOutside)
  window.addEventListener('popstate', onPop)
  stop = () => {
    ended = true
    window.removeEventListener('popstate', onPop); document.removeEventListener('visibilitychange', onVis); bannerRo?.disconnect(); bannerRo = undefined
    snaps.clear(); disposeKeyEntry()
    clearTimeout(vaultsTimer); clearInterval(poll); clearInterval(leftTimer); clearInterval(trashTimer); timers.forEach(clearTimeout); chan?.close()
    root.removeEventListener('pointerdown', idle); root.removeEventListener('keydown', idle)
    document.removeEventListener('keydown', onKey); document.removeEventListener('pointerdown', onOutside)
    unsubVaults(); listView?.dispose(); listView = undefined; stop = undefined
  }
  const stopNow = () => stop?.()

  /** One place for the drawer: `navOpen`, `.app[data-nav]` and the toggle's aria-expanded stay in step. */
  function setNav(open: boolean) {
    navOpen = open
    app.setAttribute('data-nav', open ? 'open' : 'closed')
    top.querySelector('.navtoggle')?.setAttribute('aria-expanded', String(open))
  }
  function setView(v: 'list' | 'detail') { if (v === 'list') hideKeyEntry(); view = v; app.setAttribute('data-view', v) }

  // Browser history (pm-3): every panel change, item open and settings page is one entry, so Back stays inside the app.
  // The history state holds only an opaque token and an index; what each index shows lives in `snaps` (page memory),
  // which lock, sign-out and stop clear. A URL never changes. After a lock nothing listens, so Back shows the lock screen.
  interface Snap { panel: Panel; sel?: string; filter: ListFilter; view: 'list' | 'detail'; vault: string; picked: boolean }
  const token = Math.random().toString(36).slice(2)
  const snaps = new Map<number, Snap>()
  let idx = 0
  let restoring = false
  let quiet = false
  const snapNow = (): Snap => ({ panel, sel: ctx.sel, filter: { ...filt() }, view, vault: ctx.vault.id, picked: ctx.picked === ctx.vault.id })
  const keyOf = (n: Snap) => JSON.stringify([n.panel.k, (n.panel as { tab?: string; type?: string; view?: string }).tab, (n.panel as { type?: string }).type,
    (n.panel as { row?: ItemRow }).row?.id, n.sel, n.filter, n.view, n.vault])
  function record(mode: 'push' | 'replace') {
    if (restoring) return
    const now = snapNow()
    const prev = snaps.get(idx)
    if (mode === 'push' && prev && keyOf(prev) === keyOf(now)) mode = 'replace'
    if (mode === 'push') { for (const k of [...snaps.keys()]) if (k > idx) snaps.delete(k); idx++ }
    snaps.set(idx, now)
    try { history[mode === 'push' ? 'pushState' : 'replaceState']({ bb: token, i: idx }, '') } catch { /* no history */ }
  }
  /** Back inside the app when there is an entry to go back to; `fallback` when this is the first one. */
  function back(fallback?: () => void) {
    if (idx > 0) return history.back() // onPop runs the editor's leave check
    void (async () => { if (await mayLeave()) fallback?.() })()
  }
  /** The open editor's "can I leave?" check (unsaved draft -> confirm dialog). True when nothing blocks. */
  async function mayLeave() { return panel.k !== 'edit' || !ctx.canLeave || await ctx.canLeave() }
  /** Navigation the user starts (sidebar, palette): runs `fn` at once, or after the editor's leave check when one is open. */
  let asking: Promise<boolean> | undefined // the palette calls setFilter then select: one dialog, one answer for both
  const mayLeaveOnce = () => (asking ??= mayLeave().finally(() => { asking = undefined }))
  const guarded = <A extends unknown[]>(fn: (...a: A) => void) => leaveGuard(fn, () => panel.k === 'edit', mayLeaveOnce)
  const lgo = guarded(go), lfilter = guarded(setFilter), lselect = guarded(select)
  /** The ctx the palette sees: its go/select/setFilter ask before dropping an unsaved editor; writes reach the real ctx. */
  const cmdkCtx = (): Ctx => new Proxy(ctx, { get: (t, k, r) => k === 'go' ? lgo : k === 'select' ? lselect : k === 'setFilter' ? lfilter : Reflect.get(t, k, r) })
  let popping = false
  async function onPop() {
    if (popping || restoring) return
    if (panel.k === 'edit') {
      popping = true
      let ok = true
      try { ok = await mayLeave() } finally { popping = false }
      if (!ok) { try { history.pushState({ bb: token, i: idx }, '') } catch { /* no history */ } return }
    }
    const st = history.state as { bb?: string; i?: number } | null
    const snap = st?.bb === token && typeof st.i === 'number' ? snaps.get(st.i) : undefined
    restoring = true
    try {
      if (!snap) {
        // An entry from an earlier unlock (or a reload): nothing of it is kept, show the vault home
        idx = 0; snaps.clear()
        ctx.sel = undefined; ctx.filter = {}; search.value = ''; panel = { k: 'item' }; setNav(false); setView('list')
        revealed.clear(); drawAll()
        restoring = false; record('replace')
        return
      }
      idx = st!.i!
      if (snap.vault !== ctx.vault.id) {
        const v = ctx.vaults.find((x) => x.id === snap.vault)
        if (v) { ctx.vault = v; ctx.picked = snap.picked ? v.id : undefined; await load() }
      }
      // Its vault is gone (left, or hidden by travel mode): a page of an item or of its people never opens over another vault.
      const gone = snap.vault !== ctx.vault.id
      const lost = gone && ['item', 'edit', 'history', 'share'].includes(snap.panel.k)
      ctx.filter = gone ? {} : { ...snap.filter }
      search.value = ctx.filter.q ?? ''
      ctx.sel = snap.sel && ctx.rows.some((r) => r.id === snap.sel) ? snap.sel : undefined
      revealed.clear()
      panel = lost ? { k: 'item' } : snap.panel; setNav(false); setView(lost ? 'list' : snap.view)
      drawAll()
    } finally { restoring = false }
  }
  /** The vault of an editor went while it was open, and its rows stayed for it (`readVaults`): with the editor closed they go. */
  function closedEditor(was: Panel) {
    if (was.k === 'edit' && panel.k !== 'edit' && !ctx.vaults.some((v) => v.id === ctx.vault.id)) void readVaults().catch(() => undefined)
  }
  function setFilter(f: ListFilter) {
    const was = panel
    const oldQ = filt().q
    const typing = same({ ...filt(), q: undefined }, { ...f, q: undefined }) && panel.k === 'item'
    ctx.filter = f
    if (search.value !== (f.q ?? '')) search.value = f.q ?? ''
    panel = { k: 'item' }; setNav(false); setView('list')
    if (typing) {
      drawList()
      if (!shown || !current()) drawDetail(); else drawState()
      if (!oldQ !== !f.q) drawSide()
    } else { drawList(); drawDetail(); drawSide() }
    record(typing ? 'replace' : 'push')
    closedEditor(was)
  }
  function go(p: Panel) {
    if (!mayWrite(ctx.plan) && (p.k === 'edit' || p.k === 'import')) p = p.k === 'import' ? { k: 'export' } : { k: 'item' }
    if (p.k === 'list') return setFilter(p.filter)
    const was = panel
    const leavingEdit = was.k === 'edit' && p.k === 'item' // a cancelled editor leaves no entry behind
    panel = p; setNav(false); setView('detail'); drawDetail(); drawSide()
    record(leavingEdit ? 'replace' : 'push')
    closedEditor(was)
  }
  function select(id: string) {
    const was = panel
    const leavingEdit = was.k === 'edit' // a saved editor is replaced by the item it made
    ctx.sel = id; revealed.clear(); panel = { k: 'item' }; setView('detail')
    if (was.k === 'item' && listView?.vault === ctx.vault.id) { listView.select(); drawDetail() } else { drawList(); drawDetail(); drawSide() }
    record(quiet || leavingEdit ? 'replace' : 'push')
    closedEditor(was)
  }
  const current = () => ctx.rows.find((r) => r.id === ctx.sel)

  /** The rows the list shows for the active filter (same order as the list). */
  function visible(f: ListFilter = filt()): ItemRow[] {
    let rs = ctx.rows.filter(f.trash ? (r) => !!r.item.trashed : f.archived ? (r) => !r.item.trashed && !!r.item.archived : live)
    if (f.favorites) rs = rs.filter((r) => r.item.favorite)
    if (f.tag) rs = rs.filter((r) => r.item.tags?.includes(f.tag!))
    return filterItems(rs, f.type ?? 'all', f.q ?? '')
  }
  const count = (f: (r: ItemRow) => boolean) => ctx.rows.filter(f).length
  const num = (n: number) => (loaded ? String(n) : DASH)

  /** One sidebar row: icon, label, optional count (mono) or badge (Health's red count). */
  function navItem(ic: string, label: string, on: boolean, fn: () => void, cnt?: string, badge = false) {
    return h('button', { class: 'nav' + (on ? ' on' : ''), type: 'button', 'aria-current': on ? 'page' : false, onclick: fn },
      icon(ic, 17), h('span', { class: 'nl' }, label), ...(cnt != null ? [h('span', { class: 'cnt' + (badge ? ' badge' : '') }, cnt)] : []))
  }
  function nav(ic: string, label: string, f: ListFilter, n: number) {
    return navItem(ic, label, panel.k === 'item' && same(filt(), f) || panel.k === 'edit' && same(filt(), f), () => lfilter(f), num(n))
  }
  const tool = (ic: string, label: string, p: Panel) => navItem(ic, label, panel.k === p.k, () => lgo(p))

  onHealthCount(() => drawSide())
  function healthRow() {
    const n = sideHealthCount(ctx, drawSide)
    const txt = !loaded ? DASH : n ? (n > 99 ? '99+' : String(n)) : undefined
    return navItem('sh-heart', t('shell.health'), panel.k === 'health', () => lgo({ k: 'health' }), txt, loaded && !!n)
  }
  /** The vault picker under the brand: the open vault, a menu of all of them. */
  function vaultPicker() {
    const b = h('button', { class: 'vpick', type: 'button', 'aria-haspopup': 'menu', 'aria-label': t('shell.vault.pick'),
      onclick: () => {
        const item = (v: Vault) => ({ label: v.name || t('vaults.default'), icon: v.id === ctx.vault.id ? 'check' : 'all', run: () => void setVault(v) })
        const view = (ic: string, label: string, f: ListFilter, n: number) => ({ label, icon: ic, hint: num(n), run: () => lfilter(f) })
        // Not in the sidebar (frame 35 has no room): favourites, archive, trash and the other types.
        openMenu(b, [ctx.vaults.map(item), [
          view('sh-star', t('shell.favorites'), { favorites: true }, count((r) => live(r) && !!r.item.favorite)),
          view('sh-archive', t('shell.archive'), { archived: true }, count((r) => !r.item.trashed && !!r.item.archived)),
          view('trash', t('shell.trash'), { trash: true }, count((r) => !!r.item.trashed))],
        MORE.map((ty) => view(TYPE_ICON[ty]!, t(`shell.type.${ty}`), { type: ty }, count((r) => live(r) && r.item.type === ty)))], t('shell.vault.pick'), 'vpick-menu')
      } },
    icon('all', 15), h('span', { class: 'nl' }, ctx.vault.name || t('vaults.default')), icon('chevron-down', 15))
    return b
  }
  function drawSide() {
    const typed = (ty: ItemType) => nav(TYPE_ICON[ty]!, t(`shell.type.${ty}`), { type: ty }, count((r) => live(r) && r.item.type === ty))
    const nav2 = h('div', { class: 'navscroll' },
      nav('key', t('shell.all'), {}, count(live)),
      ...MAIN.map(typed),
      ...vaultRows(),
      h('div', { class: 'sec' }, t('shell.tools')),
      healthRow(),
      tool('sh-send', t('shell.send'), { k: 'send' }),
      tool('sh-users', t('shell.shared'), { k: 'shared' }),
      tool('clock', t('shell.emergency'), { k: 'emergency' }),
      tool('sh-plane', t('shell.travel'), { k: 'travel' }),
      navItem('import', t('shell.importExport'), panel.k === 'import' || panel.k === 'export', () => lgo({ k: writable(ctx) ? 'import' : 'export' })),
    )
    side.replaceChildren(h('div', { class: 'brand' }, logoMark(26), h('span', { class: 'brand-t' }, 'Beebeeb Pass')), vaultPicker(), nav2, accountFooter())
    if (held) holdNow()
  }
  /** A save runs: a click in the list would open the old version. Lock, and on a phone the way to it, stay. */
  function hold(on: boolean) { held = on; holdNow() }
  function holdNow() {
    listCol.toggleAttribute('inert', held)
    for (const el of top.children) el.toggleAttribute('inert', held && !el.classList.contains('navtoggle'))
    for (const el of side.children) el.toggleAttribute('inert', held && !el.classList.contains('acct'))
    for (const el of side.querySelectorAll('.acct > *')) el.toggleAttribute('inert', held && !el.hasAttribute('data-lock'))
  }

  /** The Vaults section: vaultNav's rows with a "+" in the header instead of its "Vaults and types" and "New vault" rows. */
  function vaultRows(): Node[] {
    const all = vaultNav(ctx)
    const addBtn = mayWrite(ctx.plan) ? all.at(-1) as HTMLElement | undefined : undefined
    const rows = all.filter((n) => !(n instanceof HTMLElement && (n.classList.contains('vmenu-btn') || (addBtn !== undefined && n === addBtn) || n.classList.contains('sec'))))
    let i = 0
    for (const n of rows) {
      if (!(n instanceof HTMLElement) || !n.classList.contains('vrow')) continue
      const v = ctx.vaults[i++]
      const ic = n.querySelector('.nav > span:first-child')
      if (v && ic) ic.replaceChildren(icon('all', 16))
      if (!loaded) n.querySelectorAll('.cnt').forEach((c) => { c.textContent = DASH })
    }
    const plus = mayWrite(ctx.plan) ? h('button', { class: 'vadd', type: 'button', title: t('shell.vault.add'), 'aria-label': t('shell.vault.add'), onclick: () => addBtn?.click() }, icon('plus', 15)) : undefined
    return [h('div', { class: 'sec vsec' }, h('span', {}, t('vaults.section')), ...(plus ? [plus] : [])), ...rows]
  }

  const sunMoon = () => {
    const ns = 'http://www.w3.org/2000/svg'
    const svg = document.createElementNS(ns, 'svg')
    for (const [k, v] of Object.entries({ viewBox: '0 0 24 24', width: '17', height: '17', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.7', 'stroke-linecap': 'round', 'aria-hidden': 'true', class: 'ic' })) svg.setAttribute(k, v)
    const add = (tag: string, a: Record<string, string>) => { const e = document.createElementNS(ns, tag); for (const [k, v] of Object.entries(a)) e.setAttribute(k, v); svg.append(e) }
    add('circle', { cx: '12', cy: '12', r: '4' })
    for (const d of ['M12 2v2', 'M12 20v2', 'M4.9 4.9l1.4 1.4', 'M17.7 17.7l1.4 1.4', 'M2 12h2', 'M20 12h2', 'M4.9 19.1l1.4-1.4', 'M17.7 6.3l1.4-1.4']) add('path', { d })
    return svg
  }
  const leftText = () => unlockedText(lockMin, Date.now() - touchedAt)
  function accountFooter() {
    const who = h('button', { class: 'who', type: 'button', 'aria-haspopup': 'menu', 'aria-expanded': String(menu === 'account'), 'aria-label': t('shell.account.menu'),
      onclick: () => { menu = menu === 'account' ? 'none' : 'account'; drawSide() } },
    h('span', { class: 'avatar' }, (email.trim()[0] ?? '?').toUpperCase()),
    h('span', { class: 'acct-t' }, h('span', { class: 'acct-em' }, email), h('span', { class: 'acct-left' }, leftText())))
    const theme = h('button', { class: 'ghost ib', type: 'button', title: t('shell.theme'), 'aria-label': t('shell.theme'), onclick: () => {
      const dark = document.documentElement.dataset.theme ? document.documentElement.dataset.theme === 'dark' : !!window.matchMedia?.('(prefers-color-scheme: dark)').matches
      const next = dark ? 'light' : 'dark'
      applyTheme(next); void pass.setSetting('theme', next).catch(() => undefined)
    } }, sunMoon())
    const lockBtn = h('button', { class: 'ghost ib', type: 'button', 'data-lock': '1', title: t('shell.lock'), 'aria-label': t('shell.lock'), onclick: () => void lockNow() }, icon('lock', 17))
    const item = (ic: string, label: string, fn: () => void) =>
      h('button', { type: 'button', role: 'menuitem', onclick: () => { menu = 'none'; fn(); drawSide() } }, icon(ic, 16), label)
    return h('div', { class: 'acct' }, who, theme, lockBtn,
      ...(menu === 'account' ? [h('div', { class: 'pop up', role: 'menu' },
        item('gear', t('shell.settings'), () => lgo({ k: 'settings' })),
        item('user', t('shell.menu.account'), () => lgo({ k: 'account', tab: 'account' })),
        item('smartphone', t('shell.menu.approve'), () => lgo({ k: 'approve' })),
        item('log-out', t('shell.menu.signOut'), () => void signOutNow()))] : []))
  }
  async function lockNow() { await clearClipboardNow(); await pass.lock(); await render() }
  async function signOutNow() {
    const showWords = async (vaultId: string, itemId: string) => {
      let v = ctx.vaults.find((x) => x.id === vaultId)
      if (!v) { try { ctx.vaults = await pass.vaults(); v = ctx.vaults.find((x) => x.id === vaultId) } catch { /* stays on this vault */ } }
      if (v && v.id !== ctx.vault.id) {
        if (panel.k === 'edit' && !(await mayLeaveOnce())) return
        await setVault(v)
      }
      await openKeyEntry(cmdkCtx(), itemId)
    }
    if (!(await mayLeaveOnce()) || !(await askSignOut(pass, showWords, ctx.opts.typingElsewhere?.()))) return
    await clearClipboardNow(); await signingOut(() => pass.signOut()); await render()
  }

  /** The + menu (the shared typeMenu): the six types, the generator and import. */
  function openNew(anchor: HTMLElement) {
    if (!mayWrite(ctx.plan)) return
    typeMenu(anchor, (k) => { if (k === 'generator') lgo({ k: 'generator' }); else if (k === 'import') lgo({ k: 'import' }); else lgo({ k: 'edit', type: k }) })
  }

  function drawTop() {
    const canNew = writable(ctx)
    const nt = h('button', { class: 'primary sm', type: 'button', 'aria-haspopup': 'menu', disabled: !online || undefined,
      onclick: (e: Event) => openNew(e.currentTarget as HTMLElement) }, icon('plus', 16), h('span', {}, t('shell.newItem')))
    top.replaceChildren(
      h('button', { class: 'ib navtoggle', type: 'button', title: t('shell.nav.open'), 'aria-label': t('shell.nav.open'), 'aria-expanded': String(navOpen),
        onclick: () => setNav(!navOpen) }, icon('sh-menu')),
      h('div', { class: 'spacer msp' }),
      ...(canNew ? [h('button', { class: 'newround', type: 'button', 'aria-label': t('shell.newItem'), 'aria-haspopup': 'menu', disabled: !online || undefined,
        onclick: (e: Event) => openNew(e.currentTarget as HTMLElement) }, icon('plus', 18))] : []),
      mHead,
      h('div', { class: 'searchbox' }, icon('search', 18), search, h('span', { class: 'kbd', 'aria-hidden': 'true' }, /Mac|iPhone|iPad/.test(navigator.platform) ? '\u2318K' : 'Ctrl K')),
      h('div', { class: 'spacer' }),
      ...(canNew ? [h('div', { class: 'newwrap' }, nt)] : []),
      avatar(email || '?', 28),
    )
    drawHead()
    if (held) holdNow()
  }

  function measure() {
    app.style.setProperty('--banner-h', ((banners.hidden ? 0 : banners.offsetHeight || 36)) + 'px')
  }
  function drawBanners() {
    const kids: Node[] = []
    const onAsk = () => { void planNow(pass, true).then(() => status()) }
    const pb = planBanner(ctx, { onExport: panel.k === 'export' ? undefined : () => lgo({ k: 'export' }), onAsk })
    if (pb) kids.push(pb)
    if (!online && ctx.plan?.state !== 'offline') {
      kids.push(h('div', { class: 'banner', role: 'status' }, h('b', {}, icon('sh-offline', 16), t('shell.offline.title')),
        h('span', {}, t('shell.offline.body', { time: synced ? fmtDate(synced) : t('shell.offline.never') }))))
    }
    if (loadErr && stateOf() !== 'error') {
      kids.push(h('div', { class: 'banner err', role: 'alert' }, h('span', {}, loadErr || t('shell.syncError')),
        h('button', { type: 'button', onclick: () => void load().then(() => { drawBanners(); drawList(); drawSide() }) }, t('shell.retry'))))
    }
    const ask = asked.find((x) => !askedClosed.has(x.key))
    if (ask) {
      kids.push(h('div', { class: 'banner warn', role: 'status' },
        h('span', {}, t('shell.emergencyAsked', { contact: ask.email || t('shell.emergencyContact'), date: fmtDay(ask.opens) })),
        h('button', { type: 'button', class: 'sm', onclick: () => lgo({ k: 'emergency' } as Panel) }, t('shell.emergencyReview')),
        h('button', { type: 'button', class: 'ghost sm', 'aria-label': t('shell.emergencyDismiss'), onclick: () => { askedClosed.add(ask.key); drawBanners() } }, icon('x', 14))))
    }
    banners.replaceChildren(...kids)
    banners.hidden = !kids.length
    measure()
  }

  const bar = (w: number, hgt = 10) => { const e = h('span', { class: 'sk-bar' }); e.style.width = w + '%'; e.style.height = hgt + 'px'; return e }
  /** Frame 42: the list keeps its shape, only the content waits. */
  const listSkel = () => h('div', { class: 'sk-list', role: 'status', 'aria-label': t('shell.loading') },
    ...[[62, 38], [48, 28], [72, 46], [55, 34], [66, 42], [42, 22], [58, 36], [50, 30], [60, 40], [44, 24]].map(([a, b]) =>
      h('div', { class: 'sk-row' }, h('span', { class: 'sk-tile' }), h('span', { class: 'sk-txt' }, bar(a!), bar(b!, 8)))))
  const detailSkel = () => h('div', { class: 'sk-detail', 'aria-hidden': 'true' },
    h('div', { class: 'sk-head' }, h('span', { class: 'sk-tile big' }), h('span', { class: 'sk-txt' }, bar(60, 16), bar(28, 10))),
    ...[[30, 55], [24, 40], [22, 58], [26, 42]].map(([a, b]) => h('div', { class: 'sk-card' }, h('span', { class: 'sk-tile sm' }, ), h('span', { class: 'sk-txt' }, bar(a!, 8), bar(b!, 10)))))

  type StateKind = 'loading' | 'error' | 'empty' | 'none' | ''
  const stateOf = (): StateKind => {
    if (!loaded) return 'loading'
    if (panel.k !== 'item') return ''
    const f = filt()
    if (loadErr && !ctx.rows.length && !offlineCopy) return 'error'
    if (!f.q && same(f, {}) && !ctx.rows.some(live) && !loadErr) return 'empty'
    if (f.q && !visible().length) return 'none'
    return ''
  }
  let stateKey = ''
  /** The whole-page states: empty vault (41), could not load (53), no search results (54). They replace list and detail. */
  function drawState() {
    const kind = stateOf()
    app.setAttribute('data-state', kind)
    const key = kind + '|' + (kind === 'none' ? filt().q : '') + '|' + (kind === 'error' ? loadErr : '') + '|' + (kind === 'empty' ? unreadHere : '') + '|' + writable(ctx)
    if (key === stateKey) return
    stateKey = key
    bigState.hidden = !(kind === 'error' || kind === 'empty' || kind === 'none')
    if (bigState.hidden) return void bigState.replaceChildren()
    const ro = !writable(ctx)
    const btn = (label: string, fn: () => void, cls = '', ic?: string) => h('button', { class: cls, type: 'button', onclick: fn }, ...(ic ? [icon(ic, 16)] : []), label)
    if (kind === 'error') {
      bigState.replaceChildren(emptyState({ icon: 'alert-circle', title: t('shell.state.error.title'), body: t('shell.state.error.body'), actions: [
        btn(t('shell.state.error.retry'), () => void load().then(() => { drawAll(); drawBanners() }), 'primary', 'refresh'),
        btn(t('shell.state.error.offline'), () => { void pass.openCopy().then(async (ok) => {
          if (!ok) return toast(t('plan.none.noCopy'))
          offlineCopy = true
          await reloadVaults(); await load()
          drawAll(); drawBanners()
        }).catch((e) => toast(fail(e))) })] }))
    } else if (kind === 'empty') {
      const es = emptyState({ icon: 'lock', title: t('shell.state.empty.title'), body: t('shell.state.empty.body'), actions: ro ? [] : [
        btn(t('shell.state.empty.add'), () => lgo({ k: 'edit', type: 'login' }), 'primary', 'plus'),
        btn(t('shell.state.empty.import'), () => lgo({ k: 'import' }), '', 'download')] })
      if (unreadHere) es.append(h('p', { class: 'sub', role: 'status' }, unreadHere === 1 ? t('itemlist.unread1') : t('itemlist.unread', { n: String(unreadHere) })))
      // The quiet card for the apps, on a computer in the web vault only (never in the extension's own tab).
      if (ctx.opts.host === 'web' && onComputer()) es.append(appsCard())
      bigState.replaceChildren(es)
    } else {
      bigState.replaceChildren(emptyState({ icon: 'search', title: t('shell.state.none.title', { q: filt().q ?? '' }), body: t('shell.state.none.body'), actions: [
        btn(t('shell.state.none.all'), () => openCmdk(cmdkCtx())),
        btn(t('shell.state.none.clear'), () => lfilter({ ...filt(), q: undefined }), 'ghost')] }))
    }
  }

  function drawList() {
    drawBanners(); drawHead(); drawState()
    if (!loaded) { listView?.dispose(); listView = undefined; listHost.replaceChildren(listSkel()); return }
    if (!listView || listView.vault !== ctx.vault.id) {
      listView?.dispose(); listView = itemList(ctx, filt()); listHost.replaceChildren(listView.el)
    } else listView.update(filt())
  }

  const PANEL: { [K in Panel['k']]: (p: Extract<Panel, { k: K }>) => HTMLElement } = {
    item: () => { const r = current(); return !loaded ? detailSkel() : r ? itemPanel(ctx, r) : filt().q && !visible().length ? h('div', { class: 'empty big' }) : h('div', { class: 'empty big' }, h('p', {}, t('shell.empty'))) },
    edit: (p) => editPanel(ctx, p.row, p.type, p.draft as Item | undefined),
    generator: () => generatorPanel(ctx),
    import: () => importPanel(ctx),
    settings: (p) => settingsPanel(ctx, p),
    list: (p) => itemlistPanel(ctx, p),
    history: (p) => historyPanel(ctx, p),
    share: (p) => sharePanel(ctx, p),
    shared: (p) => sharedPanel(ctx, p),
    send: (p) => sendPanel(ctx, p),
    emergency: (p) => emergencyPanel(ctx, p),
    travel: (p) => travelPanel(ctx, p),
    health: (p) => healthPanel(ctx, p),
    export: (p) => exportPanel(ctx, p),
    account: (p) => accountPanel(ctx, p),
    approve: (p) => approvePanel(ctx, p),
    password: () => passwordPanel(ctx),
  }
  const TOOLS = ['health', 'send', 'shared', 'import', 'export', 'emergency', 'travel', 'generator']
  /** Layout mode from the panel kind: list (sidebar + list + detail), tool (one content column), settings (whole window). */
  const modeOf = (k: string) => k === 'settings' || k === 'account' || k === 'password' ? 'settings' : TOOLS.includes(k) ? 'tool' : 'list'
  function drawDetail() {
    disposeKeyEntry() // whatever the entry showed goes with the old panel
    app.setAttribute('data-mode', modeOf(panel.k)); drawState()
    ctx.canLeave = undefined
    drawn = panel
    const open = panel.k === 'item' ? current() : undefined
    shown = open && { id: open.id, revision: open.revision }
    const body = (PANEL[panel.k] as (p: Panel) => HTMLElement)(panel)
    detail.replaceChildren(
      h('button', { class: 'backbtn', type: 'button', onclick: () => { back(() => { if (modeOf(panel.k) === 'list') { setView('list'); record('replace') } else setFilter(filt()) }) } }, icon('back', 16), t('shell.back')), body)
  }
  /** What is being typed stays: an answer that comes late (a file that is up) draws the rest, not the open editor. */
  function drawAll() { drawSide(); drawTop(); drawList(); if (panel.k !== 'edit' || drawn !== panel || !itemTyping()) drawDetail() }

  const typing = (e: Event) => { const el = e.target as HTMLElement | null; return !!el && (/^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || el.isContentEditable) }
  function onKey(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey
    if (mod && e.shiftKey && e.key.toLowerCase() === 'l') { e.preventDefault(); return void lockNow() }
    if (held) return // a save runs: only Lock
    // An open question, dialog, menu or the palette has the keyboard: no Escape, Enter or arrow may act on the page behind it.
    if (document.querySelector('body > .dlg-scrim, body > .cmdk-scrim, body > .menu, body > .vmenu')) return
    if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'k') { e.preventDefault(); return openCmdk(cmdkCtx()) }
    if (e.key === 'Escape') {
      if (menu === 'account') { menu = 'none'; drawTop(); drawSide(); return }
      if (navOpen) { setNav(false); return }
      if (typing(e) && search.value) { setFilter({ ...filt(), q: undefined }); return }
      if (typing(e)) return (e.target as HTMLElement).blur()
      if (view === 'detail' && window.matchMedia?.('(max-width: 719px)').matches) back(() => { setView('list'); record('replace') })
      return
    }
    if (mod || e.altKey) return
    if (e.key === '/' && !typing(e)) { e.preventDefault(); search.focus(); return }
    if (panel.k === 'edit' && itemTyping()) return // no arrow or Enter beside the form takes away what is typed
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (typing(e) && e.target !== search) return
      const rs = visible()
      if (!rs.length) return
      e.preventDefault()
      const i = rs.findIndex((r) => r.id === ctx.sel)
      const n = e.key === 'ArrowDown' ? Math.min(rs.length - 1, i + 1) : Math.max(0, i < 0 ? 0 : i - 1)
      const next = rs[n]!
      if (next.id !== ctx.sel) { const keep = view; quiet = true; select(next.id); quiet = false; setView(keep); record('replace') }
      return
    }
    if (e.key === 'Enter' && !typing(e) || e.key === 'Enter' && e.target === search) {
      // A menu already took this Enter; its item is gone from the page, so the target check below cannot see it. A key that is
      // held down began on something else.
      if (e.defaultPrevented || e.repeat) return
      const rs = visible()
      if (e.target instanceof HTMLButtonElement && e.target.closest('.side, .pop, .banner, .detail')) return
      const pick = rs.find((r) => r.id === ctx.sel) ?? rs[0]
      if (pick) { e.preventDefault(); select(pick.id) }
    }
  }
  function onOutside(e: PointerEvent) {
    const el = e.target as HTMLElement | null
    if (menu === 'account' && !el?.closest('.pop, .acct')) { menu = 'none'; drawTop(); drawSide() }
  }

  drawAll()
  record('replace')
  listCol.tabIndex = -1
  listCol.focus({ preventScroll: true })
  // The page is up with its shape; the first read of the vault fills it (counts show a dash until then).
  await Promise.all([
    load(),
    Promise.all([pass.online(), pass.lastSynced()]).then(([o, at]) => { online = o; synced = at }, () => undefined),
  ])
  if (ended) return () => {}
  loaded = true
  ctx.listed = true
  // Frame 35 opens with the first item shown in the detail pane (wide layouts only; on a phone the list comes first).
  if (!ctx.sel && !mobile?.matches) ctx.sel = visible()[0]?.id
  drawAll()
  void status()
  void emptyOldTrash()
  return stopNow
}
