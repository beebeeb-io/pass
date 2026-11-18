// Sharing (PM-04d, PM-21..22): share a vault or an item by email, compare the fingerprint, roles, revoke with a password
// step-up, transfer ownership, and the "Shared with me" page. Every key and crypto step is behind PassApi (wasm).
import type { Ctx, Panel } from './ctx.ts'
import type { Invite, Member, Role, SharedItem } from '../pass.ts'
import { h, icon, toast } from './dom.ts'
import { t } from '../i18n.ts'

type SharePanel = Extract<Panel, { k: 'share' }>
const roleLabel = (r: string) => t('share.role.' + r)
/** The safety number as 8 groups of 4 digits (the first 32 digits of core's number, the same on both sides). */
export function fpGroups(n: string): string[] {
  const d = n.replace(/\D/g, '').slice(0, 32)
  return Array.from({ length: 8 }, (_, i) => d.slice(i * 4, i * 4 + 4)).filter(Boolean)
}
const who = (m: { email: string; userId: string }) => m.email || t('share.unknown', { id: m.userId.slice(0, 8) })

function dialog(title: string, body: Node[], close: () => void): HTMLElement {
  const dlg = h('div', { class: 'shr-dlg', role: 'dialog', 'aria-modal': 'true', 'aria-label': title },
    h('div', { class: 'shr-head' }, h('b', {}, title),
      h('button', { class: 'ib', type: 'button', title: t('share.close'), 'aria-label': t('share.close'), onclick: close }, icon('plus', 16))),
    h('div', { class: 'shr-body' }, ...body))
  const ov = h('div', { class: 'shr-ov' }, dlg)
  ov.addEventListener('keydown', (e) => { if (e.key === 'Escape') close() })
  ov.addEventListener('pointerdown', (e) => { if (e.target === ov) close() })
  queueMicrotask(() => (dlg.querySelector('input,button.seg-on,select') as HTMLElement | null)?.focus())
  return ov
}

function roleSelect(roles: Role[], value: Role, label: string, on: (r: Role) => void): HTMLSelectElement {
  const s = h('select', { class: 'shr-role', 'aria-label': label }, ...roles.map((r) => h('option', { value: r, selected: r === value }, roleLabel(r))))
  s.addEventListener('change', () => on(s.value as Role))
  return s
}

export function sharePanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const p = (panel?.k === 'share' ? panel : { k: 'share', vaultId: ctx.vault.id }) as SharePanel
  const vault = ctx.vaults.find((v) => v.id === p.vaultId) ?? ctx.vault
  const row = p.itemId ? ctx.rows.find((r) => r.id === p.itemId) : undefined
  const canShare = vault.role === 'owner' || vault.role === 'manager'
  const isOwner = vault.role === 'owner'
  let scope: 'item' | 'vault' = row ? 'item' : 'vault'
  let role: Role = 'viewer'
  const close = () => ctx.go({ k: 'item' })

  const email = h('input', { type: 'email', placeholder: t('share.email.ph'), autocomplete: 'off', required: true, 'aria-label': t('share.email') })
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const roleBox = h('div', { class: 'shr-seg', role: 'group', 'aria-label': t('share.permission') })
  const note = h('div', { class: 'shr-note' })
  const scopeBox = h('div', { class: 'shr-seg shr-scope', role: 'group', 'aria-label': t('share.scope') })
  const go = h('button', { class: 'primary', type: 'submit' }, t('share.send'))
  const people = h('div', { class: 'shr-people' })
  const nameOf = () => (scope === 'item' && row ? row.item.title : vault.name) || t('share.vault')

  const segs = (box: HTMLElement, items: { id: string; label: string }[], cur: string, set: (id: string) => void) =>
    box.replaceChildren(...items.map((x) => h('button', {
      type: 'button', class: x.id === cur ? 'seg-on' : '', 'aria-pressed': x.id === cur ? 'true' : 'false',
      onclick: () => { set(x.id); drawForm() },
    }, x.label)))
  function drawForm() {
    const roles: Role[] = scope === 'item' ? ['viewer', 'editor'] : ['viewer', 'editor', 'manager']
    if (!roles.includes(role)) role = 'viewer'
    if (row) segs(scopeBox, [{ id: 'item', label: t('share.scope.item') }, { id: 'vault', label: t('share.scope.vault') }], scope, (id) => { scope = id as typeof scope })
    segs(roleBox, roles.map((r) => ({ id: r, label: roleLabel(r) })), role, (id) => { role = id as Role })
    note.replaceChildren(icon('lock', 15), h('span', {}, t('share.note', { name: nameOf() })))
  }
  drawForm()

  const form = h('form', { class: 'shr-form', novalidate: true },
    ...(row ? [scopeBox] : []),
    h('label', {}, t('share.email'), email), err,
    h('div', { class: 'shr-line' }, h('span', {}, t('share.permission')), roleBox), note,
    h('div', { class: 'shr-foot' }, h('button', { type: 'button', onclick: close }, t('share.cancel')), go))
  form.addEventListener('submit', async (e) => {
    e.preventDefault()
    err.hidden = true
    go.disabled = true; go.textContent = t('share.sending')
    try {
      const addr = email.value.trim()
      if (scope === 'item' && row) { await ctx.pass.shareItem(vault.id, row.id, addr, role); toast(t('share.sentItem', { name: nameOf(), email: addr })) }
      else { await ctx.pass.invite(vault.id, addr, role); toast(t('share.sentVault', { email: addr })) }
      email.value = ''
      void drawPeople()
    } catch (x) { err.hidden = false; err.textContent = ctx.fail(x) || t('share.error') }
    go.disabled = false; go.textContent = t('share.send')
  })

  async function drawPeople() {
    let members: Member[] = []
    let pend: Invite[] = []
    try { members = await ctx.pass.members(vault.id) } catch { /* not shared yet */ }
    // the invites this vault sent (pass.invites() is the other direction: invites sent to me)
    if (canShare) try { pend = (await ctx.pass.vaultInvites?.(vault.id)) ?? [] } catch { /* no invites */ }
    const kids: Node[] = []
    if (pend.length) kids.push(h('div', { class: 'shr-sec' }, t('share.pending')), ...pend.map((i) => pendingRow(i)))
    if (members.length) kids.push(h('div', { class: 'shr-sec' }, t('share.people')), ...members.map((m) => memberRow(m)))
    else if (!pend.length) kids.push(h('div', { class: 'shr-empty' }, t('share.noone')))
    people.replaceChildren(...kids)
  }
  function pendingRow(i: Invite): HTMLElement {
    const msg = i.state === 'accepted' ? t('share.pending.accepted') : i.state === 'ready' ? t('share.pending.ready') : t('share.pending.invited')
    return h('div', { class: 'shr-row' }, h('div', { class: 'shr-who' }, h('div', {}, i.email || roleLabel(i.role)), h('small', {}, msg)),
      ...(i.state === 'accepted' && canShare ? [h('button', { class: 'primary sm', type: 'button', onclick: async (e: Event) => {
        const b = e.currentTarget as HTMLButtonElement
        b.disabled = true
        try { await ctx.pass.approveInvite(vault.id, i.id); toast(t('share.approved')); void drawPeople() } catch (x) { b.disabled = false; toast(ctx.fail(x) || t('share.error')) }
      } }, t('share.approve'))] : []))
  }
  function memberRow(m: Member): HTMLElement {
    const fp = h('div', { class: 'shr-fp', hidden: true })
    const verify = async () => {
      if (!fp.hidden) { fp.hidden = true; return }
      fp.hidden = false
      fp.replaceChildren(h('small', {}, t('share.fp.loading')))
      try {
        const g = fpGroups(await ctx.pass.fingerprint(m.userId))
        fp.replaceChildren(h('small', {}, t('share.fp.title', { who: who(m) })), h('div', { class: 'shr-groups', 'aria-label': g.join(' ') }, ...g.map((x) => h('span', {}, x))), h('small', {}, t('share.fp.help')))
      } catch (x) { fp.replaceChildren(h('div', { class: 'error' }, ctx.fail(x) || t('share.error'))) }
    }
    const mine = m.role === 'owner'
    const editable = canShare && !mine && (isOwner || m.role !== 'manager')
    const acts: Node[] = [h('button', { class: 'link', type: 'button', onclick: () => void verify() }, t('share.verify'))]
    if (editable) {
      acts.unshift(roleSelect(['viewer', 'editor', 'manager'], m.role, t('share.roleFor', { who: who(m) }), async (r) => {
        try { await ctx.pass.setRole(vault.id, m.userId, r); toast(t('share.roleChanged')) } catch (x) { toast(ctx.fail(x) || t('share.error')); void drawPeople() }
      }))
      if (isOwner) acts.push(h('button', { class: 'link', type: 'button', onclick: () => confirmTransfer(m) }, t('share.transfer')))
      acts.push(h('button', { class: 'link danger-text', type: 'button', onclick: () => revokeDialog(m) }, t('share.revoke')))
    } else acts.unshift(h('span', { class: 'shr-chip' }, roleLabel(m.role)))
    return h('div', { class: 'shr-member' }, h('div', { class: 'shr-row' }, h('div', { class: 'shr-who' }, h('div', {}, who(m))), h('div', { class: 'shr-acts' }, ...acts)), fp)
  }

  /** A second dialog on top of this one; resolves nothing, calls `done` after success. */
  function sub(title: string, kids: Node[]): { close(): void } {
    const o = dialog(title, kids, () => o.remove())
    document.body.append(o)
    return { close: () => o.remove() }
  }
  function revokeDialog(m: Member) {
    const pw = h('input', { type: 'password', autocomplete: 'current-password', required: true, 'aria-label': t('share.revoke.password') })
    const er = h('div', { class: 'error', role: 'alert', hidden: true })
    const btn = h('button', { class: 'danger wide', type: 'submit' }, t('share.revoke.confirm'))
    const f = h('form', { class: 'shr-form' },
      h('h3', {}, t('share.revoke.q', { who: who(m) })), h('p', {}, t('share.revoke.body', { who: who(m), name: nameOf() })),
      h('label', {}, t('share.revoke.password'), pw), er, btn, h('small', {}, t('share.revoke.why')))
    const d = sub(t('share.revoke.title'), [f])
    f.addEventListener('submit', async (e) => {
      e.preventDefault()
      btn.disabled = true
      try { await ctx.pass.stepUp(pw.value) } catch { er.hidden = false; er.textContent = t('share.revoke.wrong'); btn.disabled = false; return }
      try { await ctx.pass.removeMember(vault.id, m.userId); d.close(); toast(t('share.revoked')); void drawPeople() } catch (x) { er.hidden = false; er.textContent = ctx.fail(x) || t('share.error'); btn.disabled = false }
    })
  }
  function confirmTransfer(m: Member) {
    const er = h('div', { class: 'error', role: 'alert', hidden: true })
    const btn = h('button', { class: 'danger wide', type: 'button' }, t('share.transfer.confirm'))
    const d = sub(t('share.transfer'), [h('h3', {}, t('share.transfer.q', { who: who(m), name: vault.name })), h('p', {}, t('share.transfer.body')), er, btn])
    btn.addEventListener('click', async () => {
      btn.disabled = true
      try { await ctx.pass.transferOwnership(vault.id, m.userId); d.close(); toast(t('share.transferred')); await ctx.reloadVaults(); close() } catch (x) { er.hidden = false; er.textContent = ctx.fail(x) || t('share.error'); btn.disabled = false }
    })
  }

  const title = row ? t('share.title', { name: row.item.title }) : t('share.titleVault', { name: vault.name })
  const body: Node[] = canShare ? [form, people] : [h('p', { class: 'sub' }, t('share.noRights')), people]
  void drawPeople()
  // the other side accepts while this dialog is open: refresh the pending / people lists until the dialog is gone
  let mounted = false
  const poll = setInterval(() => {
    if (people.isConnected) { mounted = true; void drawPeople() } else if (mounted) clearInterval(poll)
  }, 2500)
  return dialog(title, body, close)
}

export function sharedPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const root = h('div', { class: 'shr-page' })
  const failMsg = (x: unknown) => toast(ctx.fail(x) || t('share.error'))

  let first = true
  let waiting = new Set<string>()
  let busy = false
  let again = false
  /** One draw at a time; a draw asked for meanwhile (after Accept, Leave) runs right after, so nothing stale stays. */
  async function draw() {
    if (busy) { again = true; return }
    busy = true
    try { do { again = false; await drawNow() } while (again && root.isConnected) } finally { busy = false }
  }
  async function drawNow() {
    let inv: Invite[] = []
    let items: SharedItem[] = []
    let listed = false
    try { inv = await ctx.pass.invites(); listed = true } catch { /* sharing not available */ }
    // invites() finishes an approved invite (the vault key is stored): the vault is new in the list then
    const finished = first || (listed && [...waiting].some((id) => !inv.some((i) => i.id === id)))
    first = false
    if (listed) waiting = new Set(inv.filter((i) => i.state !== 'pending').map((i) => i.id))
    if (finished) {
      const had = ctx.vaults.length
      try { await ctx.reloadVaults() } catch { /* keeps the old list */ }
      if (ctx.vaults.length !== had) { ctx.drawAll(); if (!root.isConnected) return }
    }
    try { items = await ctx.pass.sharedItems() } catch { /* none */ }
    const vaults = ctx.vaults.filter((v) => v.role !== 'owner')
    const sec = (title: string, ...rows: HTMLElement[]) => [h('div', { class: 'shr-sec' }, title), h('div', { class: 'shr-card' }, ...rows)]
    const kids: Node[] = [h('h2', {}, t('share.shared')), h('p', { class: 'sub' }, t('share.shared.sub'))]
    if (inv.length) kids.push(...sec(t('share.shared.invites'), ...inv.map((i) => h('div', { class: 'shr-row' },
      h('span', { class: 'tile' }, icon('vault', 16)),
      h('div', { class: 'shr-who' }, h('div', {}, i.vaultName || t('share.vault')), h('small', {}, [roleLabel(i.role), i.email && t('share.shared.from', { who: i.email })].filter(Boolean).join(' · '))),
      i.state === 'pending'
        ? h('button', { class: 'primary sm', type: 'button', onclick: async () => { try { await ctx.pass.acceptInvite(i.id); toast(t('share.accepted', { name: i.vaultName || t('share.vault') })); void draw() } catch (x) { failMsg(x) } } }, t('share.accept'))
        : h('span', { class: 'shr-chip' }, t('share.waitOwner'))))))
    if (vaults.length) kids.push(...sec(t('share.shared.vaults'), ...vaults.map((v) => h('div', { class: 'shr-row' },
      h('span', { class: 'tile' }, icon('vault', 16)),
      h('button', { class: 'shr-open', type: 'button', onclick: () => void ctx.setVault(v) }, h('div', {}, v.name || t('share.vault')), h('small', {}, roleLabel(v.role))),
      h('span', { class: 'shr-chip' }, roleLabel(v.role)),
      h('button', { class: 'link danger-text', type: 'button', onclick: () => leave(v.id, v.name) }, t('share.leave', { name: v.name || t('share.vault') }))))),
      h('p', { class: 'shr-help' }, t('share.leave.help')))
    if (items.length) kids.push(...sec(t('share.shared.items'), ...items.map((x) => {
      const title = x.item?.title ?? ''
      return h('div', { class: 'shr-row' },
        h('span', { class: 'tile' }, (title.trim()[0] ?? '?').toUpperCase()),
        h('div', { class: 'shr-who' }, h('div', {}, title || t('share.shared.untitled')), h('small', {}, x.item ? (x.from ? t('share.shared.from', { who: x.from }) : '') : t('share.shared.noBody'))),
        h('span', { class: 'shr-chip' }, roleLabel(x.role)))
    })))
    if (!inv.length && !vaults.length && !items.length) kids.push(h('div', { class: 'shr-empty' }, t('share.shared.empty')))
    root.replaceChildren(...kids)
  }
  function leave(id: string, name: string) {
    const nm = name || t('share.vault')
    const er = h('div', { class: 'error', role: 'alert', hidden: true })
    const btn = h('button', { class: 'danger wide', type: 'button' }, t('share.leave', { name: nm }))
    const o = dialog(t('share.leave', { name: nm }), [h('h3', {}, t('share.leave.q', { name: nm })), h('p', {}, t('share.leave.help')), er, btn], () => o.remove())
    document.body.append(o)
    btn.addEventListener('click', async () => {
      btn.disabled = true
      try { await ctx.pass.leaveVault(id); o.remove(); toast(t('share.left', { name: nm })); await ctx.reloadVaults(); void draw() } catch (x) { er.hidden = false; er.textContent = ctx.fail(x) || t('share.error'); btn.disabled = false }
    })
  }
  void draw()
  // the owner approves while this page is open: look again until nothing waits or the page is gone
  let mounted = false
  let misses = 0
  const poll = setInterval(() => {
    if (root.isConnected) { mounted = true; if (waiting.size) void draw() } else if (mounted || ++misses > 2) clearInterval(poll)
  }, 4000)
  return root
}
