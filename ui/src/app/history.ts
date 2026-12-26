// Item history panel: revisions with time and a field-level diff (names, values masked until revealed), view one, restore.
import { isKeyEntry, mayWrite } from '../pass.ts'
import type { Item, ItemRow } from '../pass.ts'
import { itemPanel } from './item.ts'
import { t } from '../i18n.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon, iconBtn, toast } from './dom.ts'
import { callout, confirmDialog } from './ui.ts'
import { fmtDate } from './format.ts'

const MASK = '••••••••••••'
const fmt = (ms: number) => fmtDate(ms)

export interface Change { name: string; value: string }

/** Every named value of an item, keyed by a stable identity, so two versions can be compared. */
export function flatten(it: Item): Map<string, Change> {
  const m = new Map<string, Change>()
  const put = (key: string, name: string, value: string) => m.set(key, { name, value })
  put('title', t('history.f.title'), it.title)
  put('type', t('history.f.type'), it.type)
  for (const f of it.fields ?? []) put(`f:${f.id}`, f.name || t('history.f.field'), f.value)
  for (const s of it.sections ?? []) for (const f of s.fields) put(`s:${s.id}:${f.id}`, `${s.name}: ${f.name || t('history.f.field')}`, f.value)
  put('urls', t('history.f.url'), (it.urls ?? []).join(', '))
  put('totp', t('history.f.totp'), it.totp ?? '')
  put('notes', t('history.f.notes'), it.notes ?? '')
  put('tags', t('history.f.tags'), (it.tags ?? []).join(', '))
  put('favorite', t('history.f.favorite'), it.favorite ? '1' : '')
  put('archived', t('history.f.archived'), it.archived ? String(it.archived) : '')
  put('trashed', t('history.f.trashed'), it.trashed ? String(it.trashed) : '')
  put('expires', t('history.f.expires'), it.expires ?? '')
  put('passkeys', t('history.f.passkeys'), (it.passkeys ?? []).map((p) => p.id).join(', '))
  put('attachments', t('history.f.attachments'), (it.attachments ?? []).map((a) => a.id + ':' + a.name).join(', '))
  return m
}

/** Fields whose value differs between `prev` and `cur` (added, changed or removed). `prev` undefined = creation: nothing to compare. */
export function diffItems(prev: Item | undefined, cur: Item): Change[] {
  if (!prev) return []
  const a = flatten(prev), b = flatten(cur)
  const out: Change[] = []
  for (const [k, v] of b) { const o = a.get(k); if ((o?.value ?? '') !== v.value) out.push(v) }
  for (const [k, v] of a) if (!b.has(k) && v.value) out.push(v)
  return out
}

function valueRow(name: string, value: string): HTMLElement {
  const v = h('span', { class: 'v masked' }, value ? MASK : '')
  let shown = false
  const btn = iconBtn('eye', t('history.reveal'), () => {
    shown = !shown
    v.textContent = shown ? value : (value ? MASK : '')
    v.classList.toggle('masked', !shown)
    btn.replaceChildren(icon(shown ? 'eye-off' : 'eye'))
    btn.title = btn.ariaLabel = t(shown ? 'history.conceal' : 'history.reveal')
  })
  return h('div', { class: 'c' }, h('span', { class: 'n' }, name), v, btn)
}

export function historyPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const row: ItemRow | undefined = panel && panel.k === 'history' ? panel.row : undefined
  const root = h('div', { class: 'hist' })
  if (!row) return root
  if (isKeyEntry(row.item)) return itemPanel(ctx, row) // no History for the "Beebeeb Pass" entry
  const vaultId = ctx.vault.id
  const trashed = !!row.item.trashed
  const canWrite = ctx.vault.role !== 'viewer' && mayWrite(ctx.plan)
  const list = h('div', { class: 'revs' }, h('p', { class: 'state' }, t('history.loading')))
  const back = () => ctx.go({ k: 'item' })

  const finish = async (msg: string) => { toast(msg); await ctx.load(); ctx.select(row.id); ctx.drawAll() }

  const untrash = h('button', { class: 'sm', type: 'button', onclick: async () => {
    try {
      const { trashed: _t, ...rest } = row.item
      await ctx.pass.saveItem(vaultId, row.id, { ...rest, updated: Date.now() }, row.revision)
      await finish(t('history.untrash.done'))
    } catch (e) { toast(ctx.fail(e)) }
  } }, t('history.untrash'))

  const fieldRows = (it: Item): HTMLElement => h('div', { class: 'group fields' },
    ...[...flatten(it).values()].filter((c) => c.value).map((c) => valueRow(c.name, c.value)))
  root.append(
    h('div', { class: 'hd' }, iconBtn('back', t('history.back'), back), h('h1', {}, row.item.title)),
    h('p', { class: 'meta' },
      h('span', {}, t('history.created', { when: fmt(row.item.created) })),
      h('span', {}, t('history.changed', { when: fmt(row.item.updated) }))),
    ...(trashed ? [callout({ tone: 'warn', icon: 'trash', title: t('history.trashed'), body: canWrite ? untrash : '' }), fieldRows(row.item)] : []),
    list)

  const BOOL = new Set([t('history.f.favorite'), t('history.f.archived'), t('history.f.trashed')])
  const revCard = (rev: { revision: number; seq?: number; createdAt: number; item: Item }, prev: Item | undefined, current: boolean): HTMLElement => {
    const changes = diffItems(prev, rev.item)
    const detail = h('div', { class: 'chg' })
    let open = false
    const viewBtn = h('button', { class: 'ghost sm', type: 'button', onclick: () => {
      open = !open
      viewBtn.textContent = t(open ? 'history.hide' : 'history.view')
      if (open) {
        const m = flatten(rev.item)
        detail.replaceChildren(...[...m.values()].filter((c) => c.value).map((c) => valueRow(c.name, c.value)))
      } else detail.replaceChildren()
    } }, t('history.view'))
    const restore = async () => {
      const ok = await confirmDialog({ title: t('history.restore.title'), body: t('history.restore.body'), confirm: t('history.restore') })
      if (!ok) return
      try { await ctx.pass.restoreRevision(vaultId, row.id, rev.revision); await finish(t('history.restore.done')) } catch (e) { toast(ctx.fail(e)) }
    }
    const summary = !prev ? t('history.first')
      : changes.length ? t('history.diff', { names: changes.map((c) => c.name).join(', ') }) : t('history.nochange')
    return h('div', { class: 'rev' + (current ? ' cur' : '') },
      h('div', { class: 'row1' },
        h('div', { class: 'txt' },
          h('b', {}, current ? t('history.current') : t('history.version', { n: rev.seq ?? rev.revision })),
          ' ',
          h('span', { class: 'when' }, fmt(rev.createdAt)),
          ' ',
          h('span', { class: 'names' }, summary)),
        viewBtn,
        ...(!current && canWrite ? [h('button', { class: 'ghost sm', type: 'button', onclick: restore }, t('history.restore'))] : [])),
      ...(changes.length ? [h('div', { class: 'chg' }, ...changes.map((c) => BOOL.has(c.name)
        ? h('div', { class: 'c' }, h('span', { class: 'n' }, c.name), h('span', { class: 'v' }, c.value ? t('history.on') : t('history.off')))
        : valueRow(c.name, c.value)))] : []),
      detail)
  }

  ctx.pass.itemHistory(vaultId, row.id).then((revs) => {
    // Newest first. The row's own revision is the current version; the rest are older saves.
    const older = revs.filter((r) => r.revision < row.revision)
    const cards: HTMLElement[] = [revCard({ revision: row.revision, seq: (older[0]?.seq ?? 0) + 1, createdAt: row.item.updated, item: row.item }, older[0]?.item, true)]
    older.forEach((r, i) => cards.push(revCard(r, older[i + 1]?.item, false)))
    list.replaceChildren(h('div', { class: 'group' }, ...cards), ...(older.length ? [] : [h('p', { class: 'state' }, t('history.empty'))]))
  }).catch((e) => list.replaceChildren(h('p', { class: 'state' }, ctx.fail(e))))
  return root
}
