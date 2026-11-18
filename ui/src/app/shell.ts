// The signed-in app (PM-03): sidebar, top bar, list column and detail column, the lock watch and the shared Ctx.
import { t } from '../i18n.ts'
import { filterItems } from '../list.ts'
import type { Item, ItemRow, ItemType, PassApi, Vault } from '../pass.ts'
import { errMessage } from '../pass.ts'
import { accountPanel } from './account.ts'
import { clearClipboardNow } from './clipboard.ts'
import { openCmdk } from './cmdk.ts'
import type { AppOptions, Ctx, ListFilter, Panel } from './ctx.ts'
import { h, ICONS, icon, lockup, navBtn } from './dom.ts'
import { editPanel } from './editor.ts'
import { emergencyPanel } from './emergency.ts'
import { exportPanel } from './export.ts'
import { generatorPanel } from './generator.ts'
import { healthPanel } from './health.ts'
import { historyPanel } from './history.ts'
import { importPanel } from './import.ts'
import { itemPanel, revealed } from './item.ts'
import { itemlistPanel } from './itemlist.ts'
import { approvePanel } from './link.ts'
import { sendPanel } from './send.ts'
import { settingsPanel } from './settings.ts'
import { sharePanel, sharedPanel } from './share.ts'
import { travelPanel } from './travel.ts'
import { noVaults, vaultNav } from './vaults.ts'

// Icons the shared set lacks; added once under `sh-` names (dom.ts builds them through the Trusted Types policy).
Object.assign(ICONS, {
  'sh-star': '<path d="m12 4 2.4 5 5.4.7-4 3.8 1 5.4L12 16.2 7.2 18.9l1-5.4-4-3.8 5.4-.7Z"/>',
  'sh-archive': '<rect x="3.5" y="5" width="17" height="4" rx="1.5"/><path d="M5 9v9.5h14V9M10 13h4"/>',
  'sh-heart': '<path d="M12 19s-7-4.3-7-9.5A4 4 0 0 1 12 8a4 4 0 0 1 7 1.5C19 14.7 12 19 12 19Z"/>',
  'sh-send': '<path d="M20 4 10 14M20 4l-6 16-4-6-6-4Z"/>',
  'sh-users': '<circle cx="9" cy="9" r="3"/><path d="M3.5 19c.6-3 3-4.5 5.5-4.5s4.9 1.5 5.5 4.5M16 6.5a3 3 0 0 1 0 5.5M18.5 15c1.4.6 2.3 1.8 2.5 4"/>',
  'sh-plane': '<path d="M3 13.5 21 5l-4.5 15-4.2-5.2L9 18l.5-4.5Z"/>',
  'sh-terminal': '<path d="m5 8 4 4-4 4M11 17h8"/>',
  'sh-wifi': '<path d="M3.5 9a13 13 0 0 1 17 0M6.5 12.5a8.5 8.5 0 0 1 11 0M9.5 16a4 4 0 0 1 5 0"/><circle cx="12" cy="19" r=".8"/>',
  'sh-menu': '<path d="M4 7h16M4 12h16M4 17h16"/>',
  'sh-chev': '<path d="m9 6 6 6-6 6"/>',
  'sh-offline': '<path d="M3 3l18 18M8 5.5A9 9 0 0 1 21 11M16.5 12a5 5 0 0 0-3.2-1.4M5 11a9 9 0 0 1 2.2-1.9M8.5 15a5 5 0 0 1 2-1.1M12 19h.01"/>',
})

const MAIN: ItemType[] = ['login', 'note', 'ssh', 'card', 'identity', 'passkey']
const MORE: ItemType[] = ['password', 'wifi', 'api_credential', 'passport', 'driver_licence', 'document', 'custom']
const NEW_TYPES: ItemType[] = ['login', 'note', 'card', 'identity', 'password', 'ssh', 'wifi', 'api_credential', 'passport', 'driver_licence', 'document', 'custom']
const TYPE_ICON: Record<string, string> = {
  login: 'lock', note: 'note', ssh: 'sh-terminal', card: 'card', identity: 'identity', passkey: 'key', password: 'key',
  wifi: 'sh-wifi', api_credential: 'key', passport: 'identity', driver_licence: 'card', document: 'note', custom: 'edit',
}

const same = (a: ListFilter, b: ListFilter) => JSON.stringify(a) === JSON.stringify(b)
const live = (r: ItemRow) => !r.item.trashed && !r.item.archived

/** Draws the signed-in app into `root`. Resolves to a stop function (clears the lock watch and listeners). */
export async function vaultApp(root: HTMLElement, pass: PassApi, opts: AppOptions, render: () => Promise<void>): Promise<() => void> {
  const fail = (e: unknown) => errMessage((e as Error).message) || (e as Error).message
  const show = (...n: Node[]) => root.replaceChildren(...n)
  let vaults: Vault[]
  try { vaults = await pass.vaults() } catch (e) {
    show(h('div', { class: 'auth' }, lockup(), h('div', { class: 'error' }, fail(e)), h('button', { onclick: () => void render() }, t('shell.retry'))))
    return () => {}
  }
  const ctx: Ctx = {
    pass, opts, vaults, vault: vaults[0]!, rows: [], sel: undefined, filter: {},
    load, reloadVaults, setVault, drawAll, go, select, fail, render, setFilter,
  }
  if (!vaults.length) { show(noVaults(ctx)); return () => {} }

  let stop: (() => void) | undefined
  let panel: Panel = { k: 'item' }
  let view: 'list' | 'detail' = 'list'
  let navOpen = false
  let moreOpen = false
  let loadErr = ''
  let online = true
  let synced = 0
  let email = ''
  let menu: 'none' | 'new' | 'account' = 'none'
  const filt = (): ListFilter => ctx.filter ?? {}

  // While locked (auto-lock, popup Lock, sign-out, a lock in another tab) drop every decrypted row and show the lock or
  // auth screen; touch() only while unlocked, so a page that shows nothing never keeps the session alive.
  const idle = () => void pass.touch()
  let busy = false
  const watch = async () => {
    if (busy) return
    busy = true
    try {
      let s: string
      try { s = await pass.state() } catch { return }
      if (s === 'unlocked') return void status()
      stop?.(); ctx.rows = []; ctx.sel = undefined; revealed.clear(); ctx.filter = {}
      await clearClipboardNow()
      await render()
    } finally { busy = false }
  }
  // Offline banner state (PM-03e): read-only while the server cannot be reached.
  async function status() {
    let on = true, at = synced
    try { on = await pass.online(); at = await pass.lastSynced() } catch { return }
    if (on === online && at === synced) return
    online = on; synced = at
    drawBanners(); drawTop()
  }

  async function load() {
    try { ctx.rows = await pass.items(ctx.vault.id); loadErr = '' } catch (e) {
      if (/locked/i.test((e as Error).message)) return void render()
      loadErr = fail(e)
    }
    if (ctx.sel && !ctx.rows.some((r) => r.id === ctx.sel)) ctx.sel = undefined
  }
  async function reloadVaults() {
    ctx.vaults = await pass.vaults()
    ctx.vault = ctx.vaults.find((v) => v.id === ctx.vault.id) ?? ctx.vaults[0] ?? ctx.vault
  }
  async function setVault(v: Vault) {
    ctx.vault = v; ctx.sel = undefined; ctx.filter = {}; search.value = ''; panel = { k: 'item' }; view = 'list'; navOpen = false
    await load(); drawAll()
  }
  await load()
  try { email = await pass.email() } catch { /* footer shows no address */ }
  try { online = await pass.online(); synced = await pass.lastSynced() } catch { /* assume online */ }

  const side = h('nav', { class: 'side', 'aria-label': t('shell.nav.label') })
  const banners = h('div', { class: 'banners' })
  const listHost = h('div', { class: 'listhost' })
  const listCol = h('section', { class: 'listcol', 'aria-label': t('shell.items.label') }, banners, listHost)
  const detail = h('main', { class: 'detail' })
  const search = h('input', { type: 'search', placeholder: t('shell.search'), 'aria-label': t('shell.search.aria') })
  search.addEventListener('input', () => setFilter({ ...filt(), q: search.value || undefined }))
  const top = h('header', { class: 'topbar' })
  const app = h('div', { class: 'app', 'data-view': view }, side,
    h('div', { class: 'mainwrap' }, top, h('div', { class: 'cols' }, listCol, h('div', { class: 'detailcol' }, detail))))
  show(app)
  root.addEventListener('pointerdown', idle)
  root.addEventListener('keydown', idle)
  const poll = setInterval(() => void watch(), 1000)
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
  stop = () => {
    clearInterval(poll); timers.forEach(clearTimeout); chan?.close()
    root.removeEventListener('pointerdown', idle); root.removeEventListener('keydown', idle)
    document.removeEventListener('keydown', onKey); document.removeEventListener('pointerdown', onOutside)
    stop = undefined
  }
  const stopNow = () => stop?.()

  function setView(v: 'list' | 'detail') { view = v; app.setAttribute('data-view', v) }
  function setFilter(f: ListFilter) {
    ctx.filter = f
    if (search.value !== (f.q ?? '')) search.value = f.q ?? ''
    panel = { k: 'item' }; navOpen = false; setView('list')
    drawList(); drawDetail(); drawSide()
  }
  function go(p: Panel) {
    if (p.k === 'list') return setFilter(p.filter)
    panel = p; navOpen = false; setView('detail'); drawDetail(); drawSide()
  }
  function select(id: string) {
    ctx.sel = id; revealed.clear(); panel = { k: 'item' }; setView('detail'); drawList(); drawDetail(); drawSide()
  }
  const current = () => ctx.rows.find((r) => r.id === ctx.sel)

  /** The rows the list shows for the active filter (same order as the list). */
  function visible(): ItemRow[] {
    const f = filt()
    let rs = ctx.rows.filter(f.trash ? (r) => !!r.item.trashed : f.archived ? (r) => !r.item.trashed && !!r.item.archived : live)
    if (f.favorites) rs = rs.filter((r) => r.item.favorite)
    if (f.tag) rs = rs.filter((r) => r.item.tags?.includes(f.tag!))
    return filterItems(rs, f.type ?? 'all', f.q ?? '')
  }
  const count = (f: (r: ItemRow) => boolean) => ctx.rows.filter(f).length

  function nav(ic: string, label: string, f: ListFilter, n: number) {
    return navBtn(ic, label, panel.k === 'item' && same(filt(), f) || panel.k === 'edit' && same(filt(), f), () => setFilter(f), n)
  }
  const tool = (ic: string, label: string, p: Panel) => navBtn(ic, label, panel.k === p.k, () => go(p))

  function drawSide() {
    const f = filt()
    const typed = (ty: ItemType) => nav(TYPE_ICON[ty]!, t(`shell.type.${ty}`), { type: ty }, count((r) => live(r) && r.item.type === ty))
    const moreActive = MORE.some((ty) => f.type === ty)
    side.replaceChildren(
      lockup(),
      nav('all', t('shell.all'), {}, count(live)),
      ...MAIN.map(typed),
      h('button', { class: 'nav more', type: 'button', 'aria-expanded': String(moreOpen || moreActive),
        onclick: () => { moreOpen = !(moreOpen || moreActive); drawSide() } },
      icon('sh-chev', 17), h('span', { class: 'nl' }, t('shell.more'))),
      ...(moreOpen || moreActive ? [h('div', { class: 'sub' }, ...MORE.map(typed))] : []),
      nav('sh-star', t('shell.favorites'), { favorites: true }, count((r) => live(r) && !!r.item.favorite)),
      nav('sh-archive', t('shell.archive'), { archived: true }, count((r) => !r.item.trashed && !!r.item.archived)),
      nav('trash', t('shell.trash'), { trash: true }, count((r) => !!r.item.trashed)),
      ...vaultNav(ctx),
      h('div', { class: 'sec' }, t('shell.tools')),
      tool('sh-heart', t('shell.health'), { k: 'health' }),
      tool('sh-send', t('shell.send'), { k: 'send' }),
      tool('sh-users', t('shell.shared'), { k: 'shared' }),
      tool('lock', t('shell.emergency'), { k: 'emergency' }),
      tool('sh-plane', t('shell.travel'), { k: 'travel' }),
      navBtn('import', t('shell.importExport'), panel.k === 'import' || panel.k === 'export', () => go({ k: 'import' })),
      h('div', { class: 'grow' }),
      h('p', { class: 'note' }, t('shell.note')),
      accountFooter(),
    )
  }

  function accountFooter() {
    const who = h('button', { class: 'who', type: 'button', 'aria-haspopup': 'menu', 'aria-expanded': String(menu === 'account'), 'aria-label': t('shell.account.menu'),
      onclick: () => { menu = menu === 'account' ? 'none' : 'account'; drawSide() } },
    h('span', { class: 'avatar' }, (email.trim()[0] ?? '?').toUpperCase()), h('span', { class: 'em' }, email))
    const gear = h('button', { class: 'ib', type: 'button', title: t('shell.settings'), 'aria-label': t('shell.settings'), onclick: () => go({ k: 'settings' }) }, icon('gear'))
    const item = (ic: string, label: string, fn: () => void) =>
      h('button', { type: 'button', role: 'menuitem', onclick: () => { menu = 'none'; fn(); drawSide() } }, icon(ic, 16), label)
    return h('div', { class: 'acct' }, who, gear,
      ...(menu === 'account' ? [h('div', { class: 'pop up', role: 'menu' },
        item('lock', t('shell.menu.lock'), () => void lockNow()),
        item('identity', t('shell.menu.account'), () => go({ k: 'account', tab: 'account' })),
        item('key', t('shell.menu.approve'), () => go({ k: 'approve' })),
        item('back', t('shell.menu.signOut'), () => void signOutNow()))] : []))
  }
  async function lockNow() { await clearClipboardNow(); await pass.lock(); await render() }
  async function signOutNow() { await clearClipboardNow(); await pass.signOut(); await render() }

  function drawTop() {
    const nt = h('button', { class: 'edit', type: 'button', 'aria-haspopup': 'menu', 'aria-expanded': String(menu === 'new'), disabled: !online || undefined,
      onclick: () => { menu = menu === 'new' ? 'none' : 'new'; drawTop() } }, icon('plus', 14), t('shell.newItem'))
    const types = NEW_TYPES.map((ty) => h('button', { type: 'button', role: 'menuitem',
      onclick: () => { menu = 'none'; go({ k: 'edit', type: ty }); drawTop() } }, icon(TYPE_ICON[ty]!, 16), t(`shell.new.${ty}`)))
    top.replaceChildren(
      h('button', { class: 'ib navtoggle', type: 'button', title: t('shell.nav.open'), 'aria-label': t('shell.nav.open'), 'aria-expanded': String(navOpen),
        onclick: () => { navOpen = !navOpen; app.setAttribute('data-nav', navOpen ? 'open' : 'closed') } }, icon('sh-menu')),
      h('div', { class: 'searchbox' }, icon('search', 16), search, h('span', { class: 'kbd', 'aria-hidden': 'true' }, /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘K' : 'Ctrl K')),
      h('div', { class: 'spacer' }),
      h('div', { class: 'newwrap' }, nt, ...(menu === 'new' ? [h('div', { class: 'pop down', role: 'menu', 'aria-label': t('shell.newItem.menu') }, ...types)] : [])),
    )
  }

  function drawBanners() {
    const kids: Node[] = []
    if (!online) {
      kids.push(h('div', { class: 'banner', role: 'status' }, h('b', {}, icon('sh-offline', 16), t('shell.offline.title')),
        h('span', {}, t('shell.offline.body', { time: synced ? new Date(synced).toLocaleString() : t('shell.offline.never') }))))
    }
    if (loadErr) {
      kids.push(h('div', { class: 'banner err', role: 'alert' }, h('span', {}, loadErr || t('shell.syncError')),
        h('button', { type: 'button', onclick: () => void load().then(() => { drawBanners(); drawList(); drawSide() }) }, t('shell.retry'))))
    }
    banners.replaceChildren(...kids)
  }

  function drawList() {
    drawBanners()
    listHost.replaceChildren(itemlistPanel(ctx, { k: 'list', filter: filt() }))
  }

  const PANEL: { [K in Panel['k']]: (p: Extract<Panel, { k: K }>) => HTMLElement } = {
    item: () => { const r = current(); return r ? itemPanel(ctx, r) : h('div', { class: 'empty big' }, icon('vault', 40), h('p', {}, t('shell.empty'))) },
    edit: (p) => editPanel(ctx, p.row, p.type, p.draft as Item | undefined),
    generator: () => generatorPanel(ctx),
    import: () => importPanel(ctx),
    settings: () => settingsPanel(ctx),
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
  }
  function drawDetail() {
    const body = (PANEL[panel.k] as (p: Panel) => HTMLElement)(panel)
    detail.replaceChildren(
      h('button', { class: 'backbtn', type: 'button', onclick: () => { setView('list') } }, icon('back', 16), t('shell.back')), body)
  }
  function drawAll() { drawSide(); drawTop(); drawList(); drawDetail() }

  const typing = (e: Event) => { const el = e.target as HTMLElement | null; return !!el && (/^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || el.isContentEditable) }
  function onKey(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey
    if (mod && e.shiftKey && e.key.toLowerCase() === 'l') { e.preventDefault(); return void lockNow() }
    if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'k') { e.preventDefault(); return openCmdk(ctx) }
    if (e.key === 'Escape') {
      if (menu !== 'none') { menu = 'none'; drawTop(); drawSide(); return }
      if (navOpen) { navOpen = false; app.setAttribute('data-nav', 'closed'); return }
      if (typing(e) && search.value) { setFilter({ ...filt(), q: undefined }); return }
      if (typing(e)) return (e.target as HTMLElement).blur()
      if (view === 'detail') setView('list')
      return
    }
    if (mod || e.altKey) return
    if (e.key === '/' && !typing(e)) { e.preventDefault(); search.focus(); return }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (typing(e) && e.target !== search) return
      const rs = visible()
      if (!rs.length) return
      e.preventDefault()
      const i = rs.findIndex((r) => r.id === ctx.sel)
      const n = e.key === 'ArrowDown' ? Math.min(rs.length - 1, i + 1) : Math.max(0, i < 0 ? 0 : i - 1)
      const next = rs[n]!
      if (next.id !== ctx.sel) { const keep = view; select(next.id); setView(keep) }
      return
    }
    if (e.key === 'Enter' && !typing(e) || e.key === 'Enter' && e.target === search) {
      const rs = visible()
      if (e.target instanceof HTMLButtonElement && e.target.closest('.side, .pop, .banner, .detail')) return
      const pick = rs.find((r) => r.id === ctx.sel) ?? rs[0]
      if (pick) { e.preventDefault(); select(pick.id) }
    }
  }
  function onOutside(e: PointerEvent) {
    const el = e.target as HTMLElement | null
    if (menu !== 'none' && !el?.closest('.pop, .newwrap, .acct')) { menu = 'none'; drawTop(); drawSide() }
  }

  drawAll()
  void status()
  return stopNow
}
