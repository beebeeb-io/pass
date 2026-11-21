import type { Ctx } from './ctx.ts'
import type { Vault } from '../pass.ts'
import { h, icon, ICONS } from './dom.ts'
import { t } from '../i18n.ts'
import { dialog, field } from './ui.ts'
import { authShell } from './authshell.ts'
import { CONFLICT_MSG, isConflict } from '../edit.ts'

const VAULT_ICONS = ['vault', 'lock', 'key', 'card', 'identity', 'note', 'all', 'login']
const COLORS = ['vault-1', 'vault-2', 'vault-3', 'vault-4', 'vault-5', 'vault-6', 'vault-7', 'vault-8']
const iconOf = (v: Vault) => (v.icon && ICONS[v.icon] ? v.icon : 'vault')
const colorOf = (v: Vault) => (COLORS.includes(v.color ?? '') ? v.color! : COLORS[0]!)
const shared = (v: Vault) => v.role !== 'owner'
const nameTaken = (ctx: Ctx, n: string, self?: string) => ctx.vaults.some((v) => v.id !== self && v.name.trim().toLowerCase() === n.toLowerCase())
const counts = new Map<string, number>()
/** One counting rule for vault rows: not trashed, not archived (same as "All items"). */
const liveN = (rs: { item: { trashed?: number; archived?: boolean | number } }[]) => rs.filter((r) => !r.item.trashed && !r.item.archived).length

const stale = new Set<string>()
const inflight = new Set<string>()

/** Mark vault counts stale (all, or just `ids`): the cached number stays shown until a fresh fetch lands. */
export function invalidateCounts(ids?: string[]) {
  for (const id of ids ?? counts.keys()) stale.add(id)
}

/** The sidebar's vault list. */
export function vaultNav(ctx: Ctx): Node[] {
  const row = (v: Vault) => {
    const cnt = h('span', { class: 'cnt', 'data-vault': v.id }, counts.has(v.id) ? String(counts.get(v.id)) : '')
    if (v.id === ctx.vault.id) { counts.set(v.id, liveN(ctx.rows)); stale.delete(v.id); cnt.textContent = String(liveN(ctx.rows)) }
    else if ((!counts.has(v.id) || stale.has(v.id)) && !inflight.has(v.id)) {
      inflight.add(v.id); stale.delete(v.id)
      void ctx.pass.items(v.id).then((r) => {
        counts.set(v.id, liveN(r))
        document.querySelectorAll('.cnt[data-vault]').forEach((e) => { if (e.getAttribute('data-vault') === v.id) e.textContent = String(liveN(r)) })
      }, () => { stale.add(v.id) }).finally(() => { inflight.delete(v.id) })
    }
    const on = v.id === ctx.vault.id
    return h('div', { class: 'vrow' },
      h('button', { class: 'nav', type: 'button', 'aria-current': on ? 'page' : false, title: shared(v) ? t('vaults.role', { role: v.role }) : false, onclick: () => void ctx.setVault(v) },
        h('span', { class: colorOf(v) ? `vc-${colorOf(v)}` : '' }, icon(iconOf(v), 17)),
        h('span', { class: 'nl' }, v.name || t('vaults.default')),
        ...(shared(v) ? [h('span', { class: 'shared' }, t('vaults.shared'))] : []), cnt),
      h('button', { class: 'vedit', type: 'button', title: t('vaults.edit'), 'aria-label': t('vaults.edit') + ': ' + (v.name || t('vaults.default')), onclick: () => vaultDialog(ctx, v) }, icon('edit', 14)))
  }
  return [
    h('div', { class: 'sec' }, t('vaults.section')),
    h('button', { class: 'nav vmenu-btn', type: 'button', 'aria-haspopup': 'menu', onclick: () => vaultMenu(ctx) }, icon('vault', 17), h('span', { class: 'nl' }, t('vaults.menu'))),
    ...ctx.vaults.map(row),
    h('button', { class: 'nav', type: 'button', onclick: () => vaultDialog(ctx) }, icon('plus', 17), h('span', { class: 'nl' }, t('vaults.new'))),
  ]
}

/** Shown instead of the app when the account has no vault: the first unlock offers one. */
export function noVaults(ctx: Ctx): HTMLElement {
  const name = h('input', { type: 'text', value: t('vaults.none.default'), maxlength: 80, autocomplete: 'off' })
  const fld = field({ label: t('vaults.none.name'), icon: 'vault', input: name })
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const go = h('button', { class: 'primary', type: 'submit' }, t('vaults.none.create'))
  const form = h('form', { class: 'vnone' }, h('h1', {}, t('vaults.none.title')), h('p', { class: 'sub' }, t('vaults.none.body')),
    fld.el, err, go)
  form.addEventListener('submit', async (e) => {
    e.preventDefault()
    if (!name.value.trim()) { err.hidden = false; err.textContent = t('vaults.nameRequired'); return }
    if (nameTaken(ctx, name.value.trim())) { err.hidden = false; err.textContent = t('vaults.nameTaken'); return }
    go.disabled = true
    try { await ctx.pass.createVault(name.value.trim()); await ctx.render() } catch (x) { err.hidden = false; err.textContent = ctx.fail(x); go.disabled = false }
  })
  queueMicrotask(() => name.select())
  return authShell([form])
}

function overlay(cls: string, body: HTMLElement): { close(): void } {
  const prev = document.activeElement as HTMLElement | null
  const o = h('div', { class: cls }, body)
  const close = () => { o.remove(); prev?.focus?.() }
  o.addEventListener('keydown', (e) => { if (e.key === 'Escape') close() })
  o.addEventListener('pointerdown', (e) => { if (e.target === o) close() })
  document.body.append(o)
  ;(o.querySelector('input,button') as HTMLElement | null)?.focus()
  return { close }
}

/** PM-03h: vaults and types menu. */
function vaultMenu(ctx: Ctx) {
  const pop = h('div', { class: 'pop', role: 'menu' })
  const m = overlay('vmenu', pop)
  const types = new Map<string, number>()
  for (const r of ctx.rows) types.set(r.item.type, (types.get(r.item.type) ?? 0) + 1)
  pop.append(h('div', { class: 'sec' }, t('vaults.section')),
    ...ctx.vaults.map((v) => h('button', { type: 'button', role: 'menuitem', onclick: () => { m.close(); void ctx.setVault(v) } },
      h('span', { class: colorOf(v) ? `vc-${colorOf(v)}` : '' }, icon(iconOf(v), 17)),
      h('span', { class: 'tx' }, v.name || t('vaults.default'), h('small', {}, t('vaults.items', { n: counts.get(v.id) ?? (v.id === ctx.vault.id ? liveN(ctx.rows) : 0) }))),
      ...(shared(v) ? [h('span', { class: 'shared' }, t('vaults.shared'))] : []), ...(v.id === ctx.vault.id ? [icon('back', 14)] : []))),
    h('button', { type: 'button', role: 'menuitem', onclick: () => { m.close(); vaultDialog(ctx) } }, icon('plus', 17), h('span', { class: 'tx' }, t('vaults.create'))),
    h('div', { class: 'sec' }, t('vaults.types')),
    h('button', { type: 'button', role: 'menuitem', onclick: () => { m.close(); ctx.setFilter?.({ vaultId: ctx.vault.id }) } }, h('span', { class: 'tx' }, t('vaults.allTypes')), h('span', { class: 'cnt' }, String(ctx.rows.length))),
    ...[...types].map(([ty, n]) => h('button', { type: 'button', role: 'menuitem', onclick: () => { m.close(); ctx.setFilter?.({ vaultId: ctx.vault.id, type: ty as never }) } },
      h('span', { class: 'tx' }, ty.replace(/_/g, ' ')), h('span', { class: 'cnt' }, String(n)))))
}

function pickers(vault: Vault | undefined, state: { icon: string; color: string }) {
  const mk = (cls: string, items: string[], key: 'icon' | 'color', content: (s: string, i: number) => Node, label: (s: string, i: number) => string) => {
    const box = h('div', { class: cls, role: 'group' })
    const draw = () => box.replaceChildren(...items.map((s, i) => h('button', { type: 'button', 'aria-pressed': state[key] === s ? 'true' : 'false', 'aria-label': label(s, i),
      class: key === 'color' ? `vbg-${s}` : (state.color ? `vc-${state.color}` : ''), onclick: () => { state[key] = s; draw() } }, content(s, i))))
    draw()
    return box
  }
  void vault
  return [
    h('label', {}, t('vaults.icon'), mk('vpick', VAULT_ICONS, 'icon', (s) => icon(s, 18), (s) => t('vaults.icon.' + s))),
    h('label', {}, t('vaults.color'), mk('vpick colors', COLORS, 'color', () => document.createTextNode(''), (_s, i) => t('vaults.colorN', { n: i + 1 }))),
  ]
}

/** New vault (no `vault`) or edit (name, icon, colour; delete for the owner). */
function vaultDialog(ctx: Ctx, vault?: Vault) {
  const state = { icon: vault ? iconOf(vault) : 'vault', color: vault ? colorOf(vault) : COLORS[0]! }
  const name = h('input', { type: 'text', value: vault?.name ?? '', maxlength: 80, autocomplete: 'off', 'aria-label': t('vaults.name') })
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const save = h('button', { class: 'primary', type: 'button', onclick: () => form.requestSubmit() }, vault ? t('vaults.save') : t('vaults.add'))
  const cancel = h('button', { type: 'button', onclick: () => m.close() }, t('vaults.cancel'))
  const del = vault && vault.role === 'owner'
    ? h('button', { class: 'link', type: 'button', onclick: () => { m.close(); deleteDialog(ctx, vault) } }, t('vaults.delete')) : undefined
  const form = h('form', { class: 'vform' }, h('label', {}, t('vaults.name'), name), ...pickers(vault, state), err)
  const m = dialog({ title: vault ? t('vaults.edit') : t('vaults.new'), body: [form], actions: [...(del ? [del] : []), cancel, save], focusFirst: name })
  const show = (msg: string, conflict = false) => {
    err.hidden = false
    err.replaceChildren(msg, ...(conflict ? [h('button', { class: 'link', type: 'button', onclick: async () => { m.close(); await ctx.reloadVaults(); ctx.drawAll() } }, t('vaults.reload'))] : []))
  }
  form.addEventListener('submit', async (e) => {
    e.preventDefault()
    const n = name.value.trim()
    if (!n) return show(t('vaults.nameRequired'))
    if (nameTaken(ctx, n, vault?.id)) return show(t('vaults.nameTaken'))
    save.disabled = true
    try {
      let id: string
      if (vault) { await ctx.pass.updateVault(vault.id, { name: n, icon: state.icon, color: state.color }, vault.revision); id = vault.id }
      else {
        const v = await ctx.pass.createVault(n)
        await ctx.pass.updateVault(v.id, { name: n, icon: state.icon, color: state.color }, v.revision)
        id = v.id
      }
      m.close()
      await ctx.reloadVaults()
      const cur = ctx.vaults.find((x) => x.id === id)
      if (cur && (!vault || vault.id === ctx.vault.id)) await ctx.setVault(cur); else ctx.drawAll()
    } catch (x) { vaultConflict(x) ? show(t('vaults.conflict'), true) : show(ctx.fail(x)); save.disabled = false }
  })
}

/** A stale vault revision, however it surfaced (raw `conflict:<rev>` or already mapped to the item wording). */
const vaultConflict = (x: unknown) => isConflict(x) || (x instanceof Error && x.message === CONFLICT_MSG)

function deleteDialog(ctx: Ctx, vault: Vault) {
  const typed = h('input', { type: 'text', autocomplete: 'off', 'aria-label': t('vaults.delete.type') })
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const ok = h('button', { class: 'danger', type: 'button', onclick: () => form.requestSubmit() }, t('vaults.delete.confirm'))
  ok.disabled = true
  typed.addEventListener('input', () => { ok.disabled = typed.value !== vault.name })
  const form = h('form', { class: 'vform' }, h('p', {}, t('vaults.delete.body')),
    ...(shared(vault) ? [h('p', {}, t('vaults.delete.shared'))] : []),
    h('label', {}, t('vaults.delete.type'), typed), err)
  const m = dialog({ title: t('vaults.delete.title', { name: vault.name }), body: [form], role: 'alertdialog',
    actions: [h('button', { type: 'button', onclick: () => m.close() }, t('vaults.cancel')), ok], focusFirst: typed })
  form.addEventListener('submit', async (e) => {
    e.preventDefault()
    if (typed.value !== vault.name) return
    ok.disabled = true
    try {
      await ctx.pass.deleteVault(vault.id, vault.revision)
      const inIt = vault.id === ctx.vault.id // reloadVaults falls back to the first vault, so ask before it
      counts.delete(vault.id); stale.delete(vault.id)
      m.close()
      await ctx.reloadVaults()
      const next = ctx.vaults.find((v) => v.id !== vault.id && ctx.vaults.length) ?? ctx.vaults[0]
      // the rows still belong to the deleted vault: load the next one before drawing, or its count caches the wrong number
      if (!ctx.vaults.length) await ctx.render(); else if (inIt && next) { counts.delete(next.id); await ctx.setVault(next) } else ctx.drawAll()
    } catch (x) {
      err.hidden = false
      err.replaceChildren(vaultConflict(x) ? t('vaults.conflict') : ctx.fail(x), ...(vaultConflict(x)
        ? [h('button', { class: 'link', type: 'button', onclick: async () => { m.close(); await ctx.reloadVaults(); ctx.drawAll() } }, t('vaults.reload'))] : []))
      ok.disabled = typed.value !== vault.name
    }
  })
}
