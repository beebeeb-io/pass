// The item list column: letter groups with an index rail, type chips, ListFilter, pinned on top, row menu, trash view.
import { applyFilter, daysLeft, expiryState, expiryEnd, listSections, railLetters, subtitle, usageKey, CHIP_TYPES, TYPE_PLURAL } from '../list.ts'
import type { Item, ItemRow, ItemType, Vault } from '../pass.ts'
import { isKeyEntry, onVaultChanged } from '../pass.ts'
import { firstCode } from '../pass/items.ts'
import { keyTile, openKeyEntry } from './key-entry.ts'
import { matchTier } from '../pass/search.ts'
import { t } from '../i18n.ts'
import { safeHref } from './item.ts'
import { copyText } from './clipboard.ts'
import type { Ctx, ListFilter, Panel } from './ctx.ts'
import { h, ICONS, icon, toast } from './dom.ts'
import { iconDomain, iconFor } from './icons.ts'
import { listMetrics, windowedList, type WindowedList } from './vlist.ts'
import { callout, confirmDialog, emptyState, favTile, menu as popMenu } from './ui.ts'
import type { MenuItem } from './ui.ts'
import { writable } from './plan.ts'

declare const BB_E2E: string | undefined
const T0 = typeof performance !== 'undefined' ? performance.now() : 0
/** Speed measurement contract: ms from script start to the first rows of the list on the page. E2E builds only. */
function markListReady() {
  if (typeof BB_E2E !== 'string' || !BB_E2E || !document.body?.dataset || document.body.dataset.listReadyMs) return
  document.body.dataset.listReadyMs = String(Math.round(performance.now() - T0))
}

const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? '\u2318' : 'Ctrl+'
const shift = /Mac|iPhone|iPad/.test(navigator.platform) ? '\u21e7' : 'Shift+'
const alt = /Mac|iPhone|iPad/.test(navigator.platform) ? '\u2325' : 'Alt+'

const usernameOf = (i: Item) => i.fields.find((f) => f.kind !== 'hidden' && f.kind !== 'otp' && /user|email/i.test(f.name) && f.value)?.value
const passwordOf = (i: Item) => (i.fields.find((f) => f.kind === 'hidden' && /pass/i.test(f.name) && f.value) ?? i.fields.find((f) => f.kind === 'hidden' && f.value))?.value
const fmtExpiry = (e: string) => { const end = expiryEnd(e); return end ? new Date(end - 1).toISOString().slice(0, e.length > 7 ? 10 : 7) : e }

/** A row of the windowed list: a section header, or an item. Heights come from the tokens (listMetrics). */
type Entry = { k: 'h'; label: string; id?: string; letter?: string } | { k: 'r'; row: ItemRow; first: boolean; last: boolean }
/** The page's list (frame 35): 62 px rows, 30 px letter headers, 4 px after a group. Under 720 px the tokens decide (the mobile web list). */
export const PAGE_METRICS = { head: 30, row: 62, gap: 4 }
export const metricsNow = () => (typeof matchMedia === 'function' && matchMedia('(max-width: 719px)').matches ? listMetrics() : PAGE_METRICS)
const chevron = () => { const c = icon('chevron-right', 16); c.classList.add('chev'); return c }
const siteIcon = (i: Item) => { const d = iconDomain(i.urls?.[0]); return d ? iconFor(d) : undefined }
const entryHeightOf = (m: { head: number; row: number; gap: number }) => (e: Entry) => (e.k === 'h' ? m.head : e.last ? m.row + m.gap : m.row)

const searchCollator = new Intl.Collator(undefined, { sensitivity: 'base' })
/** Search order of the popup: best tier first, title A-Z inside a tier. */
export function rankedForSearch(rows: ItemRow[], q: string): ItemRow[] {
  return rows.map((r) => ({ r, t: Math.max(0, matchTier(r.item, q)) }))
    .sort((a, b) => a.t - b.t || searchCollator.compare(a.r.item.title, b.r.item.title)).map((x) => x.r)
}

/** One list panel that stays: `update` takes a new filter, `select` moves the mark, `dispose` lets go of everything off the page. */
export function itemList(ctx: Ctx, filter: ListFilter): { el: HTMLElement; readonly vault: string; update(f: ListFilter): void; select(): void; dispose(): void } {
  let f: ListFilter = { ...filter }
  let rows: ItemRow[] = ctx.rows
  let vid = ctx.vault.id
  let loading = false
  let unread = 0
  let shared = new Map<string, string>() // itemId -> who shared it
  let menu: { close(): void } | undefined
  let wl: WindowedList<Entry> | undefined
  const root = h('div', { class: 'listcol il' }) // shell owns the Items landmark
  const body = h('div', { class: 'il-body' })
  const sync = () => { ctx.filter = f; ctx.setFilter?.(f) }
  // Another device changed the shown vault: one reload per 300 ms burst; gone with the list column (root off the page).
  let burst: ReturnType<typeof setTimeout> | undefined
  let seen = false
  const unsub = onVaultChanged((id) => {
    if (root.isConnected) seen = true
    else { if (seen) unsub(); return }
    if (id !== (f.vaultId ?? ctx.vault.id) || burst) return
    burst = setTimeout(() => { burst = undefined; if (root.isConnected) void reload().catch(() => undefined) }, 300)
  })

  /** `unread` from the list answer (Pass.unread; absent on an old host reads as 0). */
  const readUnread = async (vaultId: string): Promise<number> => {
    const fn = ctx.pass.unread
    if (!fn) return 0
    try { return await fn.call(ctx.pass, vaultId) || 0 } catch { return 0 }
  }

  async function reload() {
    const target = f.vaultId ?? ctx.vault.id
    if (target === ctx.vault.id) { await ctx.load(); rows = ctx.rows; vid = ctx.vault.id /* another one when the vault was gone */ } else {
      loading = true; draw()
      try { rows = await ctx.pass.items(target); vid = target } catch (e) {
        // the other vault may be gone (deleted, member removed): re-read the vault list; no error toast for that
        try { await ctx.reloadVaults(); if (!ctx.vaults.some((v) => v.id === target)) { f = { ...f, vaultId: undefined }; sync(); loading = false; return void (await reload()) } } catch { /* keeps the toast */ }
        toast(ctx.fail(e))
      }
      loading = false
    }
    unread = await readUnread(vid)
    draw()
  }

  const save = async (r: ItemRow, patch: Partial<Item>, done: string) => {
    const next: Item = { ...r.item, ...patch, updated: Date.now() }
    for (const k of Object.keys(patch) as (keyof Item)[]) if (patch[k] === undefined) delete next[k]
    try { await ctx.pass.saveItem(vid, r.id, next, r.revision); toast(done) } catch (e) { toast(ctx.fail(e)) }
    await reload()
  }
  const remove = async (list: ItemRow[], done: string) => {
    try { for (const r of list) await ctx.pass.deleteItem(vid, r.id, r.revision); toast(done) } catch (e) { toast(/key_entry_protected/.test(String(e)) ? t('itemlist.keyEntry') : ctx.fail(e)) }
    await reload()
  }
  const copied = (r: ItemRow) => void ctx.pass.recordUse(vid, r.id, usageKey(r.item), Date.now())
  const copyField = (r: ItemRow, label: string, val: string | undefined, none: string) => () =>
    val ? (copied(r), copyText(ctx.pass, val, t(label))) : toast(t(none))

  /** The vault on screen may be changed by this person (read-only members see no action that writes). */
  const canWrite = () => writable(ctx, (ctx.vaults.find((v) => v.id === vid) ?? ctx.vault).role)

  /** The "Beebeeb Pass" entry is changed only by the owner of its vault. */
  const canChange = (i: Item) => canWrite() && (!isKeyEntry(i) || (ctx.vaults.find((v) => v.id === vid) ?? ctx.vault).role === 'owner')

  function groups(r: ItemRow): MenuItem[][] {
    const i = r.item
    const write = canChange(i)
    if (i.trashed) return !write ? [] : [
      [{ label: t('itemlist.restore'), run: () => void save(r, { trashed: undefined }, t('itemlist.done.restore')) }],
      // The "Beebeeb Pass" entry is never deleted for good.
      isKeyEntry(i) ? [] :
      [{ label: t('itemlist.deleteForever'), danger: true, run: async () => {
        if (await confirmDialog({ title: t('itemlist.confirmDeleteTitle', { title: i.title }), body: t('itemlist.confirmBody'), confirm: t('itemlist.deleteForever'), cancel: t('itemlist.keep'), danger: true }))
          await remove([r], t('itemlist.done.delete')) } }],
    ]
    const others = ctx.vaults.filter((v: Vault) => v.id !== vid && (v.role === 'owner' || v.role === 'manager' || v.role === 'editor'))
    const site = i.urls[0] ? safeHref(i.urls[0]) : undefined
    const state: MenuItem[] = !write ? [] : [{ label: t(i.favorite ? 'itemlist.favOff' : 'itemlist.favOn'), run: () => void save(r, { favorite: !i.favorite }, '') },
      { label: t(i.pinned ? 'itemlist.pinOff' : 'itemlist.pinOn'), run: () => void save(r, { pinned: !i.pinned }, '') },
      i.archived
        ? { label: t('itemlist.unarchive'), run: () => void save(r, { archived: undefined }, t('itemlist.done.unarchive')) }
        : { label: t('itemlist.archive'), run: () => void save(r, { archived: Date.now() }, t('itemlist.done.archive')) }]
    const toTrash: MenuItem[] = !write ? [] : [{ label: t('itemlist.trashItem'), hint: mod + '\u232b', danger: true, run: () => void save(r, { trashed: Date.now() }, t('itemlist.done.trash')) }]
    // The "Beebeeb Pass" entry: "Copy password" opens it with the confirm card; no Share, Edit, Move or website.
    if (isKeyEntry(i)) return [
      [{ label: t('itemlist.open'), hint: '\u21b5', run: () => ctx.select(r.id) },
        ...(usernameOf(i) ? [{ label: t('itemlist.copyUser'), hint: mod + 'U', run: copyField(r, 'itemlist.labelUser', usernameOf(i), 'itemlist.noUser') }] : []),
        { label: t('itemlist.copyPass'), hint: shift + mod + 'C', run: () => openKeyEntry(ctx, r.id) }],
      state,
    ]
    return [
      [{ label: t('itemlist.open'), hint: '\u21b5', run: () => ctx.select(r.id) },
        ...(usernameOf(i) ? [{ label: t('itemlist.copyUser'), hint: mod + 'U', run: copyField(r, 'itemlist.labelUser', usernameOf(i), 'itemlist.noUser') }] : []),
        ...(passwordOf(i) ? [{ label: t('itemlist.copyPass'), hint: shift + mod + 'C', run: copyField(r, 'itemlist.labelPass', passwordOf(i), 'itemlist.noPass') }] : []),
        ...(firstCode(i) ? [{ label: t('itemlist.copyCode'), hint: alt + mod + 'C', run: async () => {
          try { const c = (await ctx.pass.totp(firstCode(i)!)).code; copied(r); await copyText(ctx.pass, c, t('itemlist.labelCode')) } catch (e) { toast(ctx.fail(e)) } } }] : []),
        ...(site ? [{ label: t('itemlist.openSite'), hint: shift + mod + 'O', run: () => { window.open(site, '_blank', 'noopener,noreferrer') } }] : [])],
      !write ? [] : [{ label: t('itemlist.share'), hint: shift + mod + 'S', run: () => ctx.go({ k: 'share', vaultId: vid, itemId: r.id }) },
        { label: t('itemlist.edit'), hint: mod + 'E', run: () => ctx.go({ k: 'edit', row: r, type: i.type }) }],
      [...state,
        ...(!write ? [] : others).map((v) => ({ label: t('itemlist.move', { vault: v.name }), run: async () => {
          try { await ctx.pass.moveItem(vid, v.id, r.id); toast(t('itemlist.done.move', { vault: v.name })) } catch (e) { toast(ctx.fail(e)) }
          await reload() } }))],
      toTrash,
    ]
  }

  function closeMenu(_refocus = true) { const m = menu; menu = undefined; m?.close() }
  function openMenu(r: ItemRow, at: { x: number; y: number }, anchor?: HTMLElement) {
    closeMenu(false)
    const gs = groups(r)
    if (!gs.length) return
    menu = popMenu(anchor ?? at, gs, t('itemlist.menu'))
  }

  function rowEl(r: ItemRow, first = true, last = true): HTMLElement {
    const i = r.item
    const ex = expiryState(i)
    const who = shared.get(r.id)
    const more = h('button', { class: 'il-more', type: 'button', 'aria-label': t('itemlist.more'), 'aria-haspopup': 'menu', tabindex: '-1',
      onclick: (e: Event) => { e.stopPropagation(); openMenu(r, { x: 0, y: 0 }, e.currentTarget as HTMLElement) } }, icon('more', 16))
    const main = h('button', { class: 'row il-row' + (r.id === ctx.sel ? ' sel' : ''), type: 'button', 'data-id': r.id, 'aria-haspopup': 'menu',
      onclick: () => ctx.select(r.id) },
      isKeyEntry(i) ? keyTile(42) : favTile(i, 42, siteIcon(i)),
      h('span', { class: 'txt' },
        h('span', { class: 't' }, i.title || t('itemlist.title')),
        h('span', { class: 's' + (i.type === 'ssh' && !f.trash && usernameOf(i) ? ' mono' : '') }, f.trash ? t(isKeyEntry(i) ? 'itemlist.dayKey' : daysLeft(i) === 0 ? 'itemlist.dayNone' : daysLeft(i) === 1 ? 'itemlist.dayLeft' : 'itemlist.daysLeft', { n: daysLeft(i) }) : subtitle(i))),
      ...(ex ? [h('span', { class: 'il-exp ' + ex, title: t(ex === 'expired' ? 'itemlist.expiredTip' : 'itemlist.expiringTip', { d: fmtExpiry(i.expires!) }) },
        t(ex === 'expired' ? 'itemlist.expired' : 'itemlist.expiring'))] : []),
      ...(who ? [h('span', { class: 'il-av', title: t('itemlist.sharedBy', { who }), 'aria-label': t('itemlist.sharedBy', { who }) }, who.trim()[0]?.toUpperCase() ?? '?')] : []),
      chevron())
    main.addEventListener('contextmenu', (e) => { e.preventDefault(); openMenu(r, { x: e.clientX, y: e.clientY }) })
    main.addEventListener('keydown', (e) => {
      const ke = e as KeyboardEvent
      if (ke.key === 'ContextMenu' || (ke.key === 'F10' && ke.shiftKey)) { ke.preventDefault(); openMenu(r, { x: 0, y: 0 }, main) }
      else if (ke.key === 'ArrowDown' || ke.key === 'ArrowUp') {
        const all = [...root.querySelectorAll<HTMLElement>('.il-row')]
        all[all.indexOf(main) + (ke.key === 'ArrowDown' ? 1 : -1)]?.focus(); ke.preventDefault()
      }
    })
    return h('div', { class: 'il-item' + (first ? ' first' : '') + (last ? ' last' : '') }, main, ...(i.trashed && !canChange(i) ? [] : [more]))
  }

  const skeleton = () => h('div', { class: 'group il-skel', role: 'status', 'aria-label': t('itemlist.loading') },
    ...Array.from({ length: 7 }, () => h('div', { class: 'row' }, h('span', { class: 'tile' }), h('span', { class: 'txt' }, h('span', { class: 'bar w1' }), h('span', { class: 'bar w2' })))))

  function draw() {
    closeMenu(false)
    const shown = applyFilter(rows, f)
    const active = applyFilter(rows, { ...f, q: undefined, type: undefined })
    const chipBtn = (label: string, type: ItemType | undefined) =>
      h('button', { class: 'chip' + (f.type === type ? ' on' : ''), type: 'button', 'aria-pressed': String(f.type === type),
        onclick: () => { f = { ...f, type }; if (!type) delete f.type; sync(); draw() } }, label)
    const empty = (ic: string, title: string, body?: string, actions?: HTMLButtonElement[]) => emptyState({ icon: ic, title, body, actions })
    const ro = !writable(ctx)
    const first = (): HTMLButtonElement[] => ro ? [] : [
      h('button', { class: 'primary', type: 'button', onclick: () => ctx.go({ k: 'edit', type: 'login' }) }, icon('plus', 14), t('itemlist.addItem')),
      h('button', { type: 'button', onclick: () => ctx.go({ k: 'import' }) }, icon('upload', 14), t('itemlist.importPw'))]

    let list: Node[]
    if (loading) list = [skeleton()]
    else if (!shown.length) {
      list = [f.q ? empty('search', t('itemlist.noMatch', { q: f.q }), t('itemlist.noMatchBody'))
        : active.length ? empty('search', t('itemlist.noResult'))
        : f.trash ? empty('trash', t('itemlist.emptyTrash')) : f.archived ? empty('archive', t('itemlist.emptyArchive')) : f.favorites ? empty('star', t('itemlist.emptyFav'))
        : empty('key', t('itemlist.emptyFirst'), t('itemlist.emptyFirstHint'), first())]
    } else {
      // Searching: one ranked list (title/host/username, then path, then the rest; A-Z inside a tier), no pinned block, no letter groups: same order as the popup.
      const searching = !!f.q?.trim()
      const s = searching ? { pinned: [] as ItemRow[], letters: [] as [string, ItemRow[]][] } : listSections(shown)
      const entries: Entry[] = []
      const section = (head: Entry, rs: ItemRow[]) => { entries.push(head); rs.forEach((r, i) => entries.push({ k: 'r', row: r, first: i === 0, last: i === rs.length - 1 })) }
      if (s.pinned.length) section({ k: 'h', label: t('itemlist.pinned'), id: 'il-L-pin' }, s.pinned)
      for (const [l, rs] of s.letters) section({ k: 'h', label: l, letter: l }, rs)
      if (searching) rankedForSearch(shown, f.q!).forEach((r, i, a) => entries.push({ k: 'r', row: r, first: i === 0, last: i === a.length - 1 }))
      // Only the rows near the viewport are in the page, however long the list is. One windowed list for the life of the panel.
      if (!wl) wl = windowedList<Entry>({ rows: entries, height: entryHeightOf(metricsNow()),
        render: (e) => e.k === 'h'
          ? h('div', { class: 'letter', ...(e.id ? { id: e.id } : {}), ...(e.letter ? { 'data-letter': e.letter } : {}) }, e.label)
          : rowEl(e.row, e.first, e.last) })
      else wl.update(entries)
      list = [wl.el]
      queueMicrotask(markListReady)
      const rail = railLetters(s.letters)
      if (rail.length > 1 && !f.trash) list.push(h('nav', { class: 'il-rail', 'aria-label': t('itemlist.index') }, ...rail.map((l) =>
        h('button', { type: 'button', tabindex: '-1', onclick: () => wl!.scrollTo(entries.findIndex((e) => e.k === 'h' && e.letter === l)) }, l))))
    }
    body.replaceChildren(...list)
    const trashed = rows.filter((r) => r.item.trashed && !isKeyEntry(r.item))
    const unreadNote = unread > 0 && !f.trash
      ? [h('p', { class: 'il-unread sub', role: 'status' }, unread === 1 ? t('itemlist.unread1') : t('itemlist.unread', { n: String(unread) }))]
      : []
    root.replaceChildren(
      h('div', { class: 'chips il-chips', role: 'group', 'aria-label': t('itemlist.chips') },
        chipBtn(t('itemlist.chipAll'), undefined), ...CHIP_TYPES.map((ty) => chipBtn(TYPE_PLURAL[ty]!, ty))),
      ...(f.trash ? [h('div', { class: 'il-trashbar' }, callout({ tone: 'info', icon: 'trash', body: t('itemlist.trashNote') }),
        ...(!canWrite() ? [] : [h('button', { class: 'edit danger', type: 'button', disabled: trashed.length ? false : true, onclick: async () => {
          if (trashed.length && await confirmDialog({ title: trashed.length === 1 ? t('itemlist.confirmEmptyTitleOne') : t('itemlist.confirmEmptyTitle', { n: trashed.length }), body: t('itemlist.confirmBody'), confirm: t('itemlist.deleteForever'), cancel: t('itemlist.keep'), danger: true })) void remove(trashed, t('itemlist.done.empty')) } }, icon('trash', 14), t('itemlist.emptyTrashBtn'))]))] : []),
      body, ...unreadNote)
  }

  draw()
  void (async () => {
    if (f.vaultId && f.vaultId !== ctx.vault.id) await reload()
    else { const n = await readUnread(vid); if (n !== unread && root.isConnected) { unread = n; draw() } }
    try { const s = await ctx.pass.sharedItems(true); shared = new Map(s.filter((x) => x.vaultId === vid && x.from).map((x) => [x.itemId, x.from!])); if (shared.size) draw() } catch { /* sharing not available */ }
  })()
  return {
    el: root,
    get vault() { return vid },
    update(next: ListFilter) {
      const prevVault = f.vaultId ?? ctx.vault.id
      f = { ...next }
      if (!f.vaultId) { rows = ctx.rows; vid = ctx.vault.id }
      if ((f.vaultId ?? ctx.vault.id) !== prevVault) void readUnread(vid).then((n) => { if (n !== unread && root.isConnected) { unread = n; draw() } }).catch(() => undefined)
      draw()
    },
    select() {
      root.querySelectorAll<HTMLElement>('.il-row').forEach((el) => el.classList.toggle('sel', el.dataset.id === ctx.sel))
    },
    dispose() {
      unsub()
      if (burst) { clearTimeout(burst); burst = undefined }
      closeMenu(false)
    },
  }
}

export function itemlistPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  return itemList(ctx, panel?.k === 'list' ? panel.filter : ctx.filter ?? {}).el
}
