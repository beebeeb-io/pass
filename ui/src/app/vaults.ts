import type { Ctx } from './ctx.ts'
import type { Invite, Vault } from '../pass.ts'
import { isKeyEntry, mayWrite, startVault } from '../pass.ts'
import { h, icon, ICONS } from './dom.ts'
import { t } from '../i18n.ts'
import { dialog, field } from './ui.ts'
import { authShell } from './authshell.ts'
import { clearClipboardNow } from './clipboard.ts'
import { sharedPanel } from './share.ts'
import { askSignOut, signingOut } from './signout.ts'
import { confirmOff, travelNow } from './travel.ts'
import { openPlans, planNow, refusedByPlan } from './plan.ts'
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
const STALE_MS = 3000
let staleTimer: ReturnType<typeof setTimeout> | undefined

function putCount(id: string, n: number) {
  counts.set(id, n)
  document.querySelectorAll('.cnt[data-vault]').forEach((e) => { if (e.getAttribute('data-vault') === id) e.textContent = String(n) })
}
/** Asks one vault's count now and puts the number in the sidebar when it lands. */
function askCount(ctx: Ctx, id: string) {
  if (inflight.has(id)) return
  inflight.add(id); stale.delete(id)
  void ctx.pass.items(id).then((r) => putCount(id, liveN(r)), () => { stale.add(id) }).finally(() => { inflight.delete(id) })
}
/** Old numbers wait for a still sidebar, then are asked one after another. */
function armStale(ctx: Ctx) {
  if (staleTimer) clearTimeout(staleTimer)
  staleTimer = setTimeout(() => {
    staleTimer = undefined
    if (!document.querySelector('.cnt[data-vault]')) return // the page is gone: nothing to show, nothing asked
    void (async () => {
      for (const id of [...stale]) {
        if (!counts.has(id) || !ctx.vaults.some((v) => v.id === id)) continue
        if (inflight.has(id)) continue
        inflight.add(id); stale.delete(id)
        try {
          const r = await ctx.pass.items(id)
          putCount(id, liveN(r))
          if (!document.querySelector('.cnt[data-vault]')) return
        } catch { stale.add(id); return } finally { inflight.delete(id) }
      }
    })()
  }, STALE_MS)
}

/** Mark vault counts stale (all, or just `ids`): the cached number stays shown until a fresh fetch lands. */
export function invalidateCounts(ids?: string[]) {
  for (const id of ids ?? counts.keys()) stale.add(id)
}

/** The sidebar's vault list. */
export function vaultNav(ctx: Ctx): Node[] {
  let old = false
  const row = (v: Vault) => {
    const cnt = h('span', { class: 'cnt', 'data-vault': v.id }, counts.has(v.id) ? String(counts.get(v.id)) : '')
    if (v.id === ctx.vault.id) { counts.set(v.id, liveN(ctx.rows)); stale.delete(v.id); cnt.textContent = String(liveN(ctx.rows)) }
    else if (ctx.listed && !counts.has(v.id)) askCount(ctx, v.id)
    else if (ctx.listed && stale.has(v.id)) old = true
    const on = v.id === ctx.vault.id
    return h('div', { class: 'vrow' },
      h('button', { class: 'nav', type: 'button', 'aria-current': on ? 'page' : false, title: shared(v) ? t('vaults.role', { role: v.role }) : false, onclick: () => void ctx.setVault(v) },
        h('span', { class: colorOf(v) ? `vc-${colorOf(v)}` : '' }, icon(iconOf(v), 17)),
        h('span', { class: 'nl' }, v.name || t('vaults.default')),
        ...(shared(v) ? [h('span', { class: 'shared' }, t('vaults.shared'))] : []), cnt),
      ...(mayWrite(ctx.plan) && !shared(v) ? [h('button', { class: 'vedit', type: 'button', title: t('vaults.edit'), 'aria-label': t('vaults.edit') + ': ' + (v.name || t('vaults.default')), onclick: () => vaultDialog(ctx, v) }, icon('edit', 14))] : []))
  }
  const rows = ctx.vaults.map(row)
  if (old) armStale(ctx)
  return [
    h('div', { class: 'sec' }, t('vaults.section')),
    h('button', { class: 'nav vmenu-btn', type: 'button', 'aria-haspopup': 'menu', onclick: () => vaultMenu(ctx) }, icon('vault', 17), h('span', { class: 'nl' }, t('vaults.menu'))),
    ...rows,
    ...(mayWrite(ctx.plan) ? [h('button', { class: 'nav', type: 'button', onclick: () => vaultDialog(ctx) }, icon('plus', 17), h('span', { class: 'nl' }, t('vaults.new')))] : []),
  ]
}

/** Shown instead of the app when the list has no vault: the first unlock offers one. Not while travel mode hides the vaults (or
 *  could not be checked): a second "Personal" would stand next to the hidden one. */
export function noVaults(ctx: Ctx): HTMLElement {
  const page = h('div', {})
  // There is no sidebar here, so the way out stands under every state of this page.
  const links = h('div', { class: 'page-links' },
    h('button', { class: 'link', type: 'button', onclick: async () => { await clearClipboardNow(); try { await ctx.pass.lock() } catch { /* the page is asked again below */ } await ctx.render() } }, t('shell.menu.lock')),
    h('button', { class: 'link', type: 'button', onclick: async () => {
      if (!(await askSignOut(ctx.pass, undefined, ctx.opts.typingElsewhere?.()))) return
      await clearClipboardNow()
      try { await signingOut(() => ctx.pass.signOut()) } catch { /* goes back to sign-in either way */ }
      await ctx.render()
    } }, t('shell.menu.signOut')))
  let cur: HTMLElement = h('p', { class: 'sub', role: 'status' }, t('shell.loading'))
  const home = () => page.replaceChildren(authShell([cur, links]))
  const put = (el: HTMLElement) => { cur.replaceWith(el); cur = el }
  const say = (title: string, body: string, label: string, run: () => void) => {
    const go = h('button', { class: 'primary', type: 'button', onclick: run }, label)
    put(h('div', { class: 'vnone' }, h('h1', {}, title), h('p', { class: 'sub', role: 'status' }, body), go))
    go.focus()
  }
  let needsPlan = false
  const sayPlan = () => { needsPlan = true; say(t('plan.start.title'), t('plan.start.body'), t('plan.choose'), () => openPlans(ctx.opts)) }
  /** The invites that wait, asked once and quietly; the page behind the row says it when that changes. No answer: no row. */
  let invited: Invite[] | undefined
  let asked = false
  const inviteRow = h('div', { class: 'nocopy-travel' }, icon('users', 16), h('span', {}, t('vaults.none.invited')),
    h('button', { class: 'sm', type: 'button', onclick: () => {
      // There is no app around this page yet: what would redraw it starts it, now that there is a vault.
      const bare = new Proxy(ctx, { get: (c, k, r) => (k === 'drawAll' || k === 'setVault' ? () => ctx.render() : Reflect.get(c, k, r)) })
      page.replaceChildren(authShell([sharedPanel(bare, undefined, (l) => { invited = l })], { back: { label: t('plan.none.back'), onClick: () => { home(); form() } } }))
    } }, t('vaults.none.seeInvite')))
  const askInvites = async (el: HTMLElement) => {
    if (!asked) {
      asked = true
      const l = await ctx.pass.invites(true).catch(() => undefined)
      if (!l) return
      invited = l
      // Reading them can finish one that the owner had approved: then there is a vault.
      if ((await ctx.pass.vaults().catch(() => [])).length) { if (el.isConnected) await ctx.render(); return }
    }
    if (invited?.length && el.isConnected) el.prepend(inviteRow)
  }
  const draw = (travel: boolean | undefined) => {
    if (travel === false) return mayWrite(ctx.plan) ? form() : sayPlan()
    if (travel) return say(t('vaults.travel.title'), t('vaults.travel.body'), t('vaults.travel.off'), () => void confirmOff(ctx).then((off) => { if (off) void ctx.render() }))
    say(t('vaults.unchecked.title'), t('vaults.unchecked.body'), t('shell.state.error.retry'), () => void ctx.render())
  }
  const form = () => {
    needsPlan = false
    const name = h('input', { type: 'text', value: t('vaults.none.default'), maxlength: 80, autocomplete: 'off' })
    const fld = field({ label: t('vaults.none.name'), icon: 'vault', input: name })
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    const go = h('button', { class: 'primary', type: 'submit' }, t('vaults.none.create'))
    const el = h('form', { class: 'vnone' }, h('h1', {}, t('vaults.none.title')), h('p', { class: 'sub' }, t('vaults.none.body')),
      fld.el, err, go)
    el.addEventListener('submit', async (e) => {
      e.preventDefault()
      if (go.disabled) return
      if (!name.value.trim()) { err.hidden = false; err.textContent = t('vaults.nameRequired'); return }
      go.disabled = true
      try {
        // Another tab or device, or a press whose answer was lost, may have made the vault meanwhile: open that one.
        if (!(await ctx.pass.vaults()).length) {
          const travel = await travelNow(ctx.pass)
          if (travel !== false) return draw(travel)
          await ctx.pass.createVault(name.value.trim())
        }
        await ctx.render()
      } catch (x) {
        if (refusedByPlan(x)) return sayPlan()
        err.hidden = false; err.textContent = ctx.fail(x); go.disabled = false
      }
    })
    put(el)
    name.select()
    void askInvites(el)
  }
  void Promise.all([travelNow(ctx.pass), planNow(ctx.pass, true)]).then(([travel, plan]) => { if (plan !== undefined) ctx.plan = plan; draw(travel) })
  // Nothing else watches here: a lock takes the page away, and typing a name counts as being there.
  const idle = () => void ctx.pass.touch()
  page.addEventListener('pointerdown', idle)
  page.addEventListener('keydown', idle)
  const timer = setInterval(async () => {
    if (!page.isConnected) return clearInterval(timer)
    let s: string | undefined
    try { s = await ctx.pass.state() } catch { return }
    if (s !== 'unlocked' && page.isConnected) { clearInterval(timer); void ctx.render() }
  }, 1000)
  // Back from the plans page: a plan that is there now opens the next step.
  const onVis = async () => {
    if (!page.isConnected) return document.removeEventListener('visibilitychange', onVis)
    if (document.visibilityState !== 'visible' || !needsPlan) return
    const plan = await planNow(ctx.pass, true)
    if (plan === undefined || !page.isConnected || !needsPlan) return
    ctx.plan = plan
    if (mayWrite(plan)) form()
  }
  document.addEventListener('visibilitychange', onVis)
  home()
  return page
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
    ...(mayWrite(ctx.plan) ? [h('button', { type: 'button', role: 'menuitem', onclick: () => { m.close(); vaultDialog(ctx) } }, icon('plus', 17), h('span', { class: 'tx' }, t('vaults.create')))] : []),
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
    ? h('button', { class: 'link', type: 'button', onclick: () => void askDelete(vault) }, t('vaults.delete')) : undefined
  const form = h('form', { class: 'vform' }, h('label', {}, t('vaults.name'), name), ...pickers(vault, state), err)
  const m = dialog({ title: vault ? t('vaults.edit') : t('vaults.new'), body: [form], actions: [...(del ? [del] : []), cancel, save], focusFirst: name })
  const show = (msg: string, conflict = false) => {
    err.hidden = false
    err.replaceChildren(msg, ...(conflict ? [h('button', { class: 'link', type: 'button', onclick: async () => { m.close(); await ctx.reloadVaults(); ctx.drawAll() } }, t('vaults.reload'))] : []))
  }
  /** The vault with the "Beebeeb Pass" entry, also when that entry is in Trash, is never deleted: say so instead of asking. */
  const askDelete = async (v: Vault) => {
    del!.disabled = true
    const rows = v.id === ctx.vault.id ? ctx.rows : await ctx.pass.items(v.id).catch(() => []) // not read: the delete itself refuses
    del!.disabled = false
    if (!form.isConnected) return
    if (rows.some((r) => isKeyEntry(r.item))) return show(t('vaults.delete.keyEntry'))
    m.close(); deleteDialog(ctx, v)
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
        const travel = await travelNow(ctx.pass) // on: the new vault would be hidden at once
        if (travel !== false) { show(t(travel ? 'vaults.travel.new' : 'vaults.unchecked.new')); save.disabled = false; return }
        id = (await ctx.pass.createVault(n, { icon: state.icon, color: state.color })).id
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
  const ok = h('button', { class: 'danger', type: 'button', onclick: () => void remove() }, t('vaults.delete.confirm'))
  ok.disabled = true
  typed.addEventListener('input', () => { ok.disabled = typed.value !== vault.name })
  const form = h('form', { class: 'vform' }, h('p', {}, t('vaults.delete.body')),
    ...(shared(vault) ? [h('p', {}, t('vaults.delete.shared'))] : []),
    h('label', {}, t('vaults.delete.type'), typed), err)
  const keep = h('button', { type: 'button', onclick: () => m.close() }, t('vaults.delete.keep'))
  const m = dialog({ title: t('vaults.delete.title', { name: vault.name }), body: [form], role: 'alertdialog', actions: [keep, ok], focusFirst: keep })
  form.addEventListener('submit', (e) => e.preventDefault()) // Enter in the name field deletes nothing: only the button does
  const remove = async () => {
    if (typed.value !== vault.name) return
    ok.disabled = true
    try {
      await ctx.pass.deleteVault(vault.id, vault.revision)
      const inIt = vault.id === ctx.vault.id // reloadVaults falls back to another vault, so ask before it
      counts.delete(vault.id); stale.delete(vault.id)
      m.close()
      await ctx.reloadVaults()
      const next = startVault(ctx.vaults.filter((v) => v.id !== vault.id)) ?? ctx.vaults[0]
      // the rows still belong to the deleted vault: load the next one before drawing, or its count caches the wrong number
      if (!ctx.vaults.length) await ctx.render(); else if (inIt && next) { counts.delete(next.id); await ctx.setVault(next, true) } else ctx.drawAll()
    } catch (x) {
      err.hidden = false
      err.replaceChildren(vaultConflict(x) ? t('vaults.conflict') : /key_entry_protected/.test(String(x)) ? t('vaults.delete.keyEntry') : ctx.fail(x), ...(vaultConflict(x)
        ? [h('button', { class: 'link', type: 'button', onclick: async () => { m.close(); await ctx.reloadVaults(); ctx.drawAll() } }, t('vaults.reload'))] : []))
      ok.disabled = typed.value !== vault.name
    }
  }
}
