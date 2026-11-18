// The item list column: letter groups with an index rail, type chips, ListFilter, pinned on top, row menu, trash view.
import { applyFilter, daysLeft, expiryState, expiryEnd, listSections, purgeable, railLetters, subtitle, typeCounts, TRASH_DAYS, TYPE_LABEL } from '../list.ts'
import type { Item, ItemRow, ItemType, Vault } from '../pass.ts'
import { t } from '../i18n.ts'
import { copyText } from './clipboard.ts'
import type { Ctx, ListFilter, Panel } from './ctx.ts'
import { h, ICONS, icon, tile, toast } from './dom.ts'

// Icons this list needs that dom.ts (not owned here) does not have yet; static trusted path data.
Object.assign(ICONS, {
  star: '<path d="m12 3.8 2.5 5.1 5.6.8-4 3.9.9 5.6-5-2.6-5 2.6.9-5.6-4-3.9 5.6-.8Z"/>',
  pin: '<path d="M9 4h6l-1 6 3 3v1.5H7V13l3-3Z"/><path d="M12 14.5V20"/>',
  more: '<circle cx="5.5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="18.5" cy="12" r="1.2"/>',
})

type Act = { id: string; label: string; run: () => void | Promise<void>; danger?: boolean }

const purged = new WeakMap<Ctx, Set<string>>() // trash purge: once per vault per unlock (a new Ctx = a new unlock)
const usernameOf = (i: Item) => i.fields.find((f) => f.kind !== 'hidden' && /user|email/i.test(f.name) && f.value)?.value
const passwordOf = (i: Item) => (i.fields.find((f) => f.kind === 'hidden' && /pass/i.test(f.name) && f.value) ?? i.fields.find((f) => f.kind === 'hidden' && f.value))?.value
const fmtExpiry = (e: string) => { const end = expiryEnd(e); return end ? new Date(end - 1).toISOString().slice(0, e.length > 7 ? 10 : 7) : e }

export function itemlistPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  let f: ListFilter = { ...(panel?.k === 'list' ? panel.filter : ctx.filter ?? {}) }
  let rows: ItemRow[] = ctx.rows
  let vid = ctx.vault.id
  let loading = false
  let shared = new Map<string, string>() // itemId -> who shared it
  let menu: HTMLElement | undefined
  const root = h('section', { class: 'listcol il', 'aria-label': t('itemlist.title') })
  const body = h('div', { class: 'il-body' })
  const search = h('input', { type: 'search', placeholder: t('itemlist.search', { n: ctx.rows.length }), 'aria-label': t('itemlist.searchLabel'), value: f.q ?? '' })
  search.addEventListener('input', () => { f = { ...f, q: search.value || undefined }; draw() })
  const sync = () => { ctx.filter = f; ctx.setFilter?.(f) }

  async function reload() {
    const target = f.vaultId ?? ctx.vault.id
    if (target === ctx.vault.id) { await ctx.load(); rows = ctx.rows; vid = target } else {
      loading = true; draw()
      try { rows = await ctx.pass.items(target); vid = target } catch (e) { toast(ctx.fail(e)) }
      loading = false
    }
    draw()
  }
  async function purge() {
    const done = purged.get(ctx) ?? new Set<string>()
    if (done.has(vid) || !purgeable(rows).length) return
    done.add(vid); purged.set(ctx, done)
    try { await ctx.pass.purgeTrash(vid, TRASH_DAYS * 86_400_000); await reload() } catch { /* retried next unlock */ }
  }

  const save = async (r: ItemRow, patch: Partial<Item>, done: string) => {
    const next: Item = { ...r.item, ...patch, updated: Date.now() }
    for (const k of Object.keys(patch) as (keyof Item)[]) if (patch[k] === undefined) delete next[k]
    try { await ctx.pass.saveItem(vid, r.id, next, r.revision); toast(done) } catch (e) { toast(ctx.fail(e)) }
    await reload()
  }
  const remove = async (list: ItemRow[], done: string) => {
    try { for (const r of list) await ctx.pass.deleteItem(vid, r.id, r.revision); toast(done) } catch (e) { toast(ctx.fail(e)) }
    await reload()
  }
  const copyField = (label: string, val: string | undefined, none: string) => () =>
    val ? copyText(ctx.pass, val, t(label)) : toast(t(none))

  function actions(r: ItemRow): Act[] {
    const i = r.item
    if (i.trashed) return [
      { id: 'restore', label: t('itemlist.restore'), run: () => save(r, { trashed: undefined }, t('itemlist.done.restore')) },
      { id: 'delete', label: t('itemlist.deleteForever'), danger: true, run: () => { if (confirm(t('itemlist.confirmDelete', { title: i.title }))) return remove([r], t('itemlist.done.delete')) } },
    ]
    const others = ctx.vaults.filter((v: Vault) => v.id !== vid && (v.role === 'owner' || v.role === 'manager' || v.role === 'editor'))
    return [
      ...(usernameOf(i) ? [{ id: 'cu', label: t('itemlist.copyUser'), run: copyField('itemlist.labelUser', usernameOf(i), 'itemlist.noUser') }] : []),
      ...(passwordOf(i) ? [{ id: 'cp', label: t('itemlist.copyPass'), run: copyField('itemlist.labelPass', passwordOf(i), 'itemlist.noPass') }] : []),
      ...(i.totp ? [{ id: 'cc', label: t('itemlist.copyCode'), run: async () => {
        try { await copyText(ctx.pass, (await ctx.pass.totp(i.totp!)).code, t('itemlist.labelCode')) } catch (e) { toast(ctx.fail(e)) } } }] : []),
      { id: 'fav', label: t(i.favorite ? 'itemlist.favOff' : 'itemlist.favOn'), run: () => save(r, { favorite: !i.favorite }, '') },
      { id: 'pin', label: t(i.pinned ? 'itemlist.pinOff' : 'itemlist.pinOn'), run: () => save(r, { pinned: !i.pinned }, '') },
      i.archived
        ? { id: 'arch', label: t('itemlist.unarchive'), run: () => save(r, { archived: undefined }, t('itemlist.done.unarchive')) }
        : { id: 'arch', label: t('itemlist.archive'), run: () => save(r, { archived: Date.now() }, t('itemlist.done.archive')) },
      ...others.map((v) => ({ id: 'mv' + v.id, label: t('itemlist.move', { vault: v.name }), run: async () => {
        try { await ctx.pass.moveItem(vid, v.id, r.id); toast(t('itemlist.done.move', { vault: v.name })) } catch (e) { toast(ctx.fail(e)) }
        await reload() } })),
      { id: 'share', label: t('itemlist.share'), run: () => ctx.go({ k: 'share', vaultId: vid, itemId: r.id }) },
      { id: 'trash', label: t('itemlist.trashItem'), danger: true, run: () => save(r, { trashed: Date.now() }, t('itemlist.done.trash')) },
    ]
  }

  function closeMenu(refocus = true) {
    const m = menu; menu = undefined
    if (!m) return
    const from = m.dataset.row; m.remove()
    if (refocus && from) root.querySelector<HTMLElement>(`[data-id="${CSS.escape(from)}"]`)?.focus()
  }
  function openMenu(r: ItemRow, at: { x: number; y: number }, anchor?: HTMLElement) {
    closeMenu(false)
    const acts = actions(r)
    const m = h('div', { class: 'il-menu', role: 'menu', 'aria-label': t('itemlist.menu'), 'data-row': r.id })
    for (const a of acts) {
      m.append(h('button', { class: 'il-mi' + (a.danger ? ' danger' : ''), role: 'menuitem', type: 'button', tabindex: '-1',
        onclick: () => { closeMenu(); void a.run() } }, a.label))
    }
    m.addEventListener('keydown', (e) => {
      const items = [...m.querySelectorAll<HTMLElement>('[role=menuitem]')]
      const at = items.indexOf(document.activeElement as HTMLElement)
      if (e.key === 'ArrowDown') items[(at + 1) % items.length]?.focus()
      else if (e.key === 'ArrowUp') items[(at - 1 + items.length) % items.length]?.focus()
      else if (e.key === 'Home') items[0]?.focus()
      else if (e.key === 'End') items.at(-1)?.focus()
      else if (e.key === 'Escape' || e.key === 'Tab') closeMenu()
      else return
      e.preventDefault(); e.stopPropagation()
    })
    root.append(m); menu = m
    const box = root.getBoundingClientRect()
    const top = anchor ? anchor.getBoundingClientRect().bottom : at.y
    const left = anchor ? anchor.getBoundingClientRect().left : at.x
    m.style.setProperty('--x', `${Math.max(4, Math.min(left - box.left, box.width - 224))}px`)
    m.style.setProperty('--y', `${Math.max(4, top - box.top + root.scrollTop)}px`)
    m.querySelector<HTMLElement>('[role=menuitem]')?.focus()
  }

  function rowEl(r: ItemRow): HTMLElement {
    const i = r.item
    const ex = expiryState(i)
    const who = shared.get(r.id)
    const star = h('button', { class: 'il-star' + (i.favorite ? ' on' : ''), type: 'button', 'aria-pressed': String(!!i.favorite),
      'aria-label': t('itemlist.favorite'), title: t('itemlist.favorite'), tabindex: '-1',
      onclick: (e: Event) => { e.stopPropagation(); void save(r, { favorite: !i.favorite }, '') } }, icon('star', 14))
    const more = h('button', { class: 'il-more', type: 'button', 'aria-label': t('itemlist.more'), 'aria-haspopup': 'menu', tabindex: '-1',
      onclick: (e: Event) => { e.stopPropagation(); openMenu(r, { x: 0, y: 0 }, e.currentTarget as HTMLElement) } }, icon('more', 16))
    const main = h('button', { class: 'row il-row' + (r.id === ctx.sel ? ' sel' : ''), type: 'button', 'data-id': r.id, 'aria-haspopup': 'menu',
      onclick: () => ctx.select(r.id) },
      tile(i),
      h('span', { class: 'txt' },
        h('span', { class: 't' }, i.title || t('itemlist.title')),
        h('span', { class: 's' }, f.trash ? t('itemlist.daysLeft', { n: daysLeft(i) }) : subtitle(i))),
      ...(ex ? [h('span', { class: 'il-exp ' + ex, title: t(ex === 'expired' ? 'itemlist.expiredTip' : 'itemlist.expiringTip', { d: fmtExpiry(i.expires!) }) },
        t(ex === 'expired' ? 'itemlist.expired' : 'itemlist.expiring'))] : []),
      ...(who ? [h('span', { class: 'il-av', title: t('itemlist.sharedBy', { who }), 'aria-label': t('itemlist.sharedBy', { who }) }, who.trim()[0]?.toUpperCase() ?? '?')] : []),
      ...(i.pinned ? [h('span', { class: 'il-pin', 'aria-hidden': 'true' }, icon('pin', 13))] : []))
    main.addEventListener('contextmenu', (e) => { e.preventDefault(); openMenu(r, { x: e.clientX, y: e.clientY }) })
    main.addEventListener('keydown', (e) => {
      const ke = e as KeyboardEvent
      if (ke.key === 'ContextMenu' || (ke.key === 'F10' && ke.shiftKey)) { ke.preventDefault(); openMenu(r, { x: 0, y: 0 }, main) }
      else if (ke.key === 'ArrowDown' || ke.key === 'ArrowUp') {
        const all = [...root.querySelectorAll<HTMLElement>('.il-row')]
        all[all.indexOf(main) + (ke.key === 'ArrowDown' ? 1 : -1)]?.focus(); ke.preventDefault()
      }
    })
    return h('div', { class: 'il-item' }, main, ...(f.trash ? [] : [star]), more)
  }

  const skeleton = () => h('div', { class: 'group il-skel', role: 'status', 'aria-label': t('itemlist.loading') },
    ...Array.from({ length: 7 }, () => h('div', { class: 'row' }, h('span', { class: 'tile' }), h('span', { class: 'txt' }, h('span', { class: 'bar w1' }), h('span', { class: 'bar w2' })))))

  function viewTitle() {
    return f.trash ? t('itemlist.trash') : f.archived ? t('itemlist.archived') : f.favorites ? t('itemlist.favorites')
      : f.vaultId ? (ctx.vaults.find((v) => v.id === f.vaultId)?.name ?? ctx.vault.name) : f.type ? TYPE_LABEL[f.type] : f.tag ? `#${f.tag}` : t('itemlist.all')
  }

  function draw() {
    closeMenu(false)
    const shown = applyFilter(rows, f)
    const active = applyFilter(rows, { ...f, q: undefined, type: undefined })
    const chips = typeCounts(rows, { ...f, q: undefined })
    const chipBtn = (label: string, type: ItemType | undefined, n: number) =>
      h('button', { class: 'chip' + (f.type === type ? ' on' : ''), type: 'button', 'aria-pressed': String(f.type === type),
        onclick: () => { f = { ...f, type }; if (!type) delete f.type; sync(); draw() } }, `${label} ${n}`)
    const empty = (title: string, hint?: string, ...extra: Node[]) =>
      h('div', { class: 'empty il-empty' }, h('p', { class: 'il-et' }, title), ...(hint ? [h('p', {}, hint)] : []), ...extra)

    let list: Node[]
    if (loading) list = [skeleton()]
    else if (!shown.length) {
      list = [f.q ? empty(t('itemlist.noResult'), t('itemlist.noResultFor', { q: f.q }))
        : active.length ? empty(t('itemlist.noResult'))
        : f.trash ? empty(t('itemlist.emptyTrash')) : f.archived ? empty(t('itemlist.emptyArchive')) : f.favorites ? empty(t('itemlist.emptyFav'))
        : empty(t('itemlist.emptyFirst'), t('itemlist.emptyFirstHint'),
          h('button', { class: 'edit', type: 'button', onclick: () => ctx.go({ k: 'edit', type: 'login' }) }, icon('plus', 14), t('itemlist.new')),
          h('button', { class: 'edit', type: 'button', onclick: () => ctx.go({ k: 'import' }) }, icon('import', 14), t('itemlist.import')))]
    } else {
      const s = listSections(shown)
      list = [
        ...(s.pinned.length ? [h('div', { class: 'letter', id: 'il-L-pin' }, t('itemlist.pinned')), h('div', { class: 'group' }, ...s.pinned.map(rowEl))] : []),
        ...s.letters.flatMap(([l, rs]) => [h('div', { class: 'letter', 'data-letter': l }, l), h('div', { class: 'group' }, ...rs.map(rowEl))]),
      ]
      const rail = railLetters(s.letters)
      if (rail.length > 1 && !f.trash) list.push(h('nav', { class: 'il-rail', 'aria-label': t('itemlist.index') }, ...rail.map((l) =>
        h('button', { type: 'button', tabindex: '-1', onclick: () => body.querySelector(`[data-letter="${l}"]`)?.scrollIntoView({ block: 'start' }) }, l))))
    }
    body.replaceChildren(...list)
    const trashed = rows.filter((r) => r.item.trashed)
    root.replaceChildren(
      h('div', { class: 'listbar' }, h('h2', {}, viewTitle()),
        f.trash
          ? h('button', { class: 'edit danger', type: 'button', disabled: trashed.length ? false : true, onclick: () => {
            if (trashed.length && confirm(t('itemlist.confirmEmpty', { n: trashed.length }))) void remove(trashed, t('itemlist.done.empty')) } }, icon('trash', 14), t('itemlist.emptyTrashBtn'))
          : h('button', { class: 'edit', type: 'button', onclick: () => ctx.go({ k: 'edit', type: f.type ?? 'login' }) }, icon('plus', 14), t('itemlist.new'))),
      h('div', { class: 'search' }, icon('search', 18), search),
      ...(f.trash ? [h('p', { class: 'note' }, t('itemlist.trashNote'))] : []),
      ...(chips.length > 1 || f.type ? [h('div', { class: 'chips il-chips', role: 'group', 'aria-label': t('itemlist.chips') },
        chipBtn(t('itemlist.chipAll'), undefined, chips.reduce((a, [, n]) => a + n, 0)),
        ...chips.map(([ty, n]) => chipBtn(TYPE_LABEL[ty], ty, n)))] : []),
      body)
    search.placeholder = t('itemlist.search', { n: active.length })
  }

  root.addEventListener('keydown', (e) => { if (e.key === 'Escape' && menu) { closeMenu(); e.stopPropagation() } })
  root.addEventListener('pointerdown', (e) => { if (menu && !menu.contains(e.target as Node)) closeMenu(false) })
  draw()
  void (async () => {
    if (f.vaultId && f.vaultId !== ctx.vault.id) await reload()
    try { const s = await ctx.pass.sharedItems(); shared = new Map(s.filter((x) => x.vaultId === vid && x.from).map((x) => [x.itemId, x.from!])); if (shared.size) draw() } catch { /* sharing not available */ }
    await purge()
  })()
  return root
}
