// Sharing (PM-04d, PM-21..22): share a vault or an item by email, compare the fingerprint, roles, revoke with a password
// step-up, transfer ownership, and the "Shared with me" page. Every key and crypto step is behind PassApi (wasm).
import type { Ctx, Panel } from './ctx.ts'
import type { Invite, Member, OutgoingShare, PeerError, Role, SharedItem } from '../pass.ts'
import { peerError } from '../pass/share.ts'
import { h, icon, toast } from './dom.ts'
import { avatar, callout, confirmDialog, field, pill, segmented } from './ui.ts'
import { t } from '../i18n.ts'
import { fmtDate } from './format.ts'
import { copyText } from './clipboard.ts'
import { createSendLink, revokeSendLink, OPENS } from './send.ts'
import { toggleSwitch } from './ui.ts'

const LINK_EXP = [{ k: '1h', secs: 3600 }, { k: '1d', secs: 86400 }, { k: '7d', secs: 7 * 86400 }, { k: '30d', secs: 30 * 86400 }]

type SharePanel = Extract<Panel, { k: 'share' }>
/** The link as shown: no scheme, a short id and a short key. The copy button still copies the whole link. */
export function shortLink(url: string): string {
  const m = /^https?:\/\/([^/]+)\/s\/([^#?/]+)(?:#(k=)?(.*))?$/.exec(url)
  if (!m) return url
  return `${m[1]}/s/${m[2]!.slice(0, 8)}${m[4] ? '#k=' + m[4].slice(0, 16) : ''}`
}
/** PM-21l draws the shield as a plain outline; the shared icon has a check inside it. */
const plainShield = (c: HTMLElement) => { c.querySelector('svg path:nth-of-type(2)')?.remove(); return c }
const roleLabel = (r: string) => t('share.role.' + r)
/** The safety number as 12 groups of 5 digits (all 60 digits of core's number, the same on both sides). */
export function fpGroups(n: string): string[] {
  const d = n.replace(/\D/g, '').slice(0, 60)
  return Array.from({ length: 12 }, (_, i) => d.slice(i * 5, i * 5 + 5)).filter(Boolean)
}
const groupsEl = (digits: string, cls = '') => {
  const g = fpGroups(digits)
  return h('div', { class: ('shr-groups ' + cls).trim(), 'aria-label': g.join(' ') }, ...g.map((x) => h('span', {}, x)))
}
const who = (m: { email: string; userId: string; self?: boolean }) => (m.self ? t('share.you') : m.email || t('share.unknownMember'))
const EMAIL_OK = /^[^@\s]+@[^@\s]+\.[^@\s]+$/
/** A required "the numbers match" checkbox; `on` fires with the new state. */
function matchBox(label: string, on: (v: boolean) => void): HTMLElement {
  const c = h('input', { type: 'checkbox', 'aria-label': label }) as HTMLInputElement
  c.addEventListener('change', () => on(c.checked))
  return h('label', { class: 'shr-match' }, c, h('span', {}, label))
}

/** The shared "Compare numbers" dialog of the receiving side: the same 60 digits the sender sees. Ticking "match" and confirming
 *  marks the pin compared (the number of exactly the key fingerprint shown), then `done` runs. */
function compareDialog(ctx: Ctx, userId: string, who: string, done: () => void) {
  const er = h('div', { class: 'error', role: 'alert', hidden: true })
  const digits = h('div', {}, h('small', {}, t('share.fp.loading')))
  const ok = h('button', { class: 'primary wide', type: 'button', disabled: true }, t('share.compare.confirm')) as HTMLButtonElement
  let fp = ''
  const o = dialog(t('share.compare'), [h('h3', {}, t('share.card.title', { who })), digits, h('small', {}, t('share.compare.help')),
    matchBox(t('share.card.match'), (v) => { ok.disabled = !v || !fp }), er, ok], () => o.remove())
  document.body.append(o)
  ctx.pass.fingerprint(userId).then((sf) => { fp = sf.key_fp; digits.replaceChildren(groupsEl(sf.digits)) },
    (x) => { er.hidden = false; er.textContent = ctx.fail(x) || t('share.error') })
  ok.addEventListener('click', async () => {
    ok.disabled = true
    try {
      if (!(await ctx.pass.markCompared?.(userId, fp))) throw new Error(t('share.compare.nopin'))
      o.remove(); toast(t('share.compare.done')); done()
    } catch (x) { er.hidden = false; er.textContent = ctx.fail(x) || t('share.error'); ok.disabled = false }
  })
}
/** "Unverified" until the number was compared on this device; a button to compare when the sender's id is known. */
function senderMarks(ctx: Ctx, compared: boolean | undefined, userId: string | undefined, who: string, redraw: () => void): Node[] {
  return [
    ...(compared ? [] : [h('span', { class: 'shr-chip shr-unver' }, t('share.unverified'))]),
    ...(userId && !compared ? [h('button', { class: 'link', type: 'button', onclick: () => compareDialog(ctx, userId, who, redraw) }, t('share.compare'))] : []),
  ]
}

function dialog(title: string, body: Node[], close: () => void, submit?: HTMLButtonElement): HTMLElement {
  // PI-21 header Share under 720px: mirrors the form's Share button (incl. the compare gate's disabled state)
  const hs = h('button', { class: 'primary sm shr-hshare', type: 'button', onclick: () => submit?.click() }, submit?.textContent ?? '') as HTMLButtonElement
  if (submit) {
    const sync = () => { hs.disabled = submit.disabled; hs.textContent = submit.textContent }
    sync()
    new MutationObserver(sync).observe(submit, { attributes: true, attributeFilter: ['disabled'], childList: true, characterData: true, subtree: true })
  }
  const dlg = h('div', { class: 'dlg shr-dlg', role: 'dialog', 'aria-modal': 'true', 'aria-label': title },
    h('div', { class: 'dlg-head' },
      h('button', { class: 'ghost sm shr-hcancel', type: 'button', onclick: close }, t('share.cancel')),
      h('div', { class: 'dlg-title' }, title),
      h('button', { class: 'dlg-x ghost', type: 'button', title: t('share.close'), 'aria-label': t('share.close'), onclick: close }, icon('x', 14)),
      ...(submit ? [hs] : [])),
    h('div', { class: 'dlg-body shr-body' }, ...body))
  const ov = h('div', { class: 'dlg-scrim shr-ov' }, dlg)
  // Escape at document level (focus may be anywhere); only the topmost dialog closes
  const esc = (e: KeyboardEvent) => {
    if (!ov.isConnected) { document.removeEventListener('keydown', esc); return }
    if (e.key !== 'Escape') return
    const all = document.querySelectorAll('.dlg-scrim')
    if (all[all.length - 1] === ov) { document.removeEventListener('keydown', esc); close() }
  }
  document.addEventListener('keydown', esc)
  ov.addEventListener('pointerdown', (e) => { if (e.target === ov) close() })
  queueMicrotask(() => (dlg.querySelector('input,[aria-pressed="true"],select') as HTMLElement | null)?.focus())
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
  const roleBox = h('div', { class: 'shr-segbox' })
  const note = h('div', { class: 'shr-note' })
  const scopeBox = h('div', { class: 'shr-segbox' })
  let ovEl: HTMLElement | undefined
  const go = h('button', { class: 'primary sm', type: 'submit' }, t('share.send'))
  const card = h('div', { class: 'shr-card-cmp', hidden: true })
  const waiting = h('div', { class: 'shr-wait', role: 'status', hidden: true })
  /** The person to compare with: a first contact (`compare_required`) or a changed key (`peer_key_changed`). Share stays off until ticked. */
  let cmp: { e: PeerError; email: string; ok: boolean } | undefined
  const people = h('div', { class: 'shr-people' })
  const modeBox = h('div', { class: 'shr-segbox' })
  const linkBox = h('div', { class: 'shr-form shr-link', hidden: true })
  /** The Link tab's footer sits under the body (full width, hairline above), like the frame. */
  const linkFoot = h('div', { class: 'dlg-foot shr-lfoot', hidden: true })
  let mode: 'person' | 'link' = 'person'
  /** A link made in this dialog: switching tabs keeps its ready state instead of redrawing the options. */
  let linkMade = false
  const nameOf = () => (scope === 'item' && row ? row.item.title : vault.name) || t('share.vault')

  const segs = (box: HTMLElement, label: string, items: { id: string; label: string }[], cur: string, set: (id: string) => void) =>
    box.replaceChildren(segmented({ label, options: items.map((x) => ({ value: x.id, label: x.label })), value: cur, onChange: (id) => { set(id); drawForm() } }))
  const titleFor = () => (scope === 'item' && row ? t('share.title', { name: row.item.title }) : t('share.titleVault', { name: vault.name }))
  function drawForm() {
    const roles: Role[] = scope === 'item' ? ['viewer', 'editor'] : ['viewer', 'editor', 'manager']
    if (!roles.includes(role)) role = 'viewer'
    if (row) {
      const ms = segmented({ label: t('share.scope'), options: [{ value: 'person', label: t('share.mode.person') }, { value: 'link', label: t('share.mode.link') }], value: mode, onChange: (v) => { mode = v as typeof mode; showMode() } })
      ms.classList.add('full')
      modeBox.replaceChildren(ms)
    }
    if (row) segs(scopeBox, t('share.scope'), [{ id: 'item', label: t('share.scope.item') }, { id: 'vault', label: t('share.scope.vault') }], scope, (id) => { scope = id as typeof scope })
    segs(roleBox, t('share.permission'), roles.map((r) => ({ id: r, label: roleLabel(r) })), role, (id) => { role = id as Role })
    note.replaceChildren(callout({ tone: 'info', icon: 'info', body: t('share.note', { name: nameOf() }) }))
    const ttl = titleFor()
    const te = ovEl?.querySelector('.dlg-title'); if (te) te.textContent = ttl
    ovEl?.querySelector('.dlg')?.setAttribute('aria-label', ttl)
  }
  drawForm()
  function showMode() {
    form.hidden = mode === 'link'; linkBox.hidden = mode !== 'link'; linkFoot.hidden = mode !== 'link'; people.hidden = mode === 'link'
    ovEl?.classList.toggle('shr-linkmode', mode === 'link')
    if (mode === 'link' && !linkMade) drawLink()
  }
  /** The Link tab: options, then the ready state. The link is made by the Send create path; the key is only in the URL fragment. */
  function drawLink() {
    if (!row) return
    let exp = LINK_EXP[2]!, max = OPENS[1]!
    const seg = (label: string, options: { value: string; label: string }[], value: string, onChange: (v: string) => void) =>
      h('div', { class: 'field sd-opt' }, h('span', { class: 't-label' }, label), segmented({ label, options, value, onChange }))
    const pw = h('input', { type: 'password', class: 'sd-pw', autocomplete: 'new-password', 'aria-label': t('share.link.pwLabel') }) as HTMLInputElement
    const pwField = field({ label: t('share.link.pwLabel'), icon: 'lock', input: pw, hint: t('share.link.pwHelp') }).el
    pwField.hidden = true
    const sw = toggleSwitch({ label: t('share.link.pwTitle'), checked: false, onChange: (v) => { pwField.hidden = !v; if (v) pw.focus(); drawInfo() } })
    const info = h('div', {})
    const lerr = h('p', { class: 'sd-err', role: 'alert', hidden: true })
    const drawInfo = () => info.replaceChildren(callout({ tone: 'info', icon: 'info', body: t('share.link.info', { pw: sw.checked ? t('share.link.infoPw') : '', name: nameOf(), n: t(`send.max.${max}`) }) }))
    drawInfo()
    const create = h('button', { class: 'primary sm', type: 'button' }, t('send.form.create')) as HTMLButtonElement
    create.addEventListener('click', async () => {
      if (sw.checked && !pw.value) { pw.focus(); return }
      create.disabled = true; create.textContent = t('send.form.creating'); lerr.hidden = true
      try {
        const r = await createSendLink(ctx, row.id, exp.secs, max, sw.checked ? pw.value : undefined)
        linkMade = true
        ready(r.id, r.url, exp.secs, max, sw.checked, exp.k)
      } catch (x) { lerr.textContent = ctx.fail(x) || t('share.error'); lerr.hidden = false; create.disabled = false; create.textContent = t('send.form.create') }
    })
    linkBox.replaceChildren(
      seg(t('send.form.expires'), LINK_EXP.map((e) => ({ value: e.k, label: e.k === '30d' ? t('share.link.exp30d') : t(`send.exp.${e.k}`) })), exp.k, (v) => { exp = LINK_EXP.find((e) => e.k === v)! }),
      seg(t('send.form.opens'), OPENS.map((n) => ({ value: String(n), label: t(`send.max.${n}`) })), String(max), (v) => { max = Number(v); drawInfo() }),
      h('div', { class: 'sd-pwbox' }, icon('lock', 16), h('div', { class: 'sd-pwt' }, h('b', {}, t('share.link.pwTitle')), h('small', {}, t('share.link.pwSub'))), sw),
      pwField, info, lerr)
    linkFoot.replaceChildren(h('button', { class: 'ghost sm', type: 'button', onclick: close }, t('share.cancel')), create)
  }
  function ready(id: string, url: string, secs: number, max: number, hasPw: boolean, expK: string) {
    const span = expK === '30d' ? t('share.link.exp30d') : t(`send.exp.${expK}`)
    const doCopy = () => void copyText(ctx.pass, url, t('send.ready.copyLabel'))
    const copyBtn = h('button', { class: 'primary sm', type: 'button', onclick: doCopy }, icon('copy', 14), t('share.link.copy')) as HTMLButtonElement
    const revokeBtn = h('button', { class: 'ghost sm shr-rv', type: 'button' }, t('share.link.revoke')) as HTMLButtonElement
    revokeBtn.addEventListener('click', async () => {
      if (!await confirmDialog({ title: t('send.revokeTitle'), body: t('send.revokeConfirm'), confirm: t('send.revoke'), danger: true })) return
      revokeBtn.disabled = true
      try { await revokeSendLink(ctx, id); linkMade = false; toast(t('send.revoked')); mode = 'person'; drawForm(); showMode() } catch (x) { revokeBtn.disabled = false; toast(ctx.fail(x) || t('share.error')) }
    })
    linkBox.replaceChildren(
      h('div', { class: 'shr-ok', role: 'status' }, icon('check', 16), t('share.link.created', { span })),
      h('div', { class: 'field' }, h('span', { class: 't-label' }, t('share.link.label')), h('div', { class: 'sd-url' }, h('code', { 'data-testid': 'send-url', title: url }, shortLink(url)),
        h('button', { class: 'ghost shr-cp', type: 'button', title: t('share.link.copyIcon'), 'aria-label': t('share.link.copyIcon'), onclick: doCopy }, icon('copy', 14)))),
      h('div', { class: 'sd-exp' }, h('span', { class: 'shr-badge', 'aria-hidden': 'true' }, expK), h('div', {}, h('b', {}, t('send.ready.expires', { when: span })), h('small', {}, t(max === 1 ? 'share.link.left1' : 'share.link.left', { n: String(max), pw: hasPw ? t('share.link.asks') : '' }).trim()))),
      plainShield(callout({ tone: 'warn', icon: 'shield', body: t('share.link.keyNote', { pw: hasPw ? t('share.link.infoPw') : '' }) })),
      )
    linkFoot.replaceChildren(revokeBtn, copyBtn)
    copyBtn.focus()
  }

  // "Found": the address belongs to a contact this device already pinned (the server has no address lookup).
  const found = h('span', { class: 'shr-chip', hidden: true }, t('share.found'))
  let seq = 0
  email.addEventListener('input', () => {
    err.hidden = true; if (cmp) { cmp = undefined; drawCard() }
    const n = ++seq, v = email.value.trim().toLowerCase()
    found.hidden = true
    if (ctx.pass.knowsEmail && EMAIL_OK.test(v)) void ctx.pass.knowsEmail(v).then((k) => { if (n === seq) found.hidden = !k }).catch(() => undefined)
  })
  function drawCard() {
    waiting.hidden = true
    const e = cmp?.e
    go.disabled = !!cmp && !cmp.ok
    if (!cmp || !e || e.code === 'invite_not_accepted') { card.hidden = true; card.replaceChildren(); return }
    const c = cmp
    card.hidden = false
    card.replaceChildren(...(e.code === 'peer_key_changed'
      ? [h('div', { class: 'error', role: 'alert' },
          h('b', {}, t('share.changed.title', { who: c.email })), h('p', {}, t('share.changed.body')),
          h('small', {}, t('share.changed.old')), e.oldDigits ? groupsEl(e.oldDigits) : h('div', {}, t('share.changed.none')),
          h('small', {}, t('share.changed.new')), groupsEl(e.newDigits)),
        matchBox(t('share.changed.match'), (v) => { c.ok = v; go.disabled = !v })]
      : [h('b', {}, t('share.card.title', { who: c.email })), groupsEl(e.digits), h('small', {}, t('share.card.help')),
        matchBox(t('share.card.match'), (v) => { c.ok = v; go.disabled = !v })]))
  }
  const form = h('form', { class: 'shr-form', novalidate: true },
    ...(row ? [scopeBox] : []),
    h('label', {}, t('share.email'), email), found, err, card,
    h('div', { class: 'shr-line' }, h('span', {}, t('share.permission')), roleBox), note,
    waiting, h('div', { class: 'dlg-foot shr-foot' }, h('button', { class: 'ghost sm', type: 'button', onclick: close }, t('share.cancel')), go))
  form.addEventListener('submit', async (e) => {
    e.preventDefault()
    err.hidden = true
    const addr = email.value.trim().toLowerCase()
    const shown = (m: string) => { err.hidden = false; err.textContent = m }
    if (!EMAIL_OK.test(addr)) return shown(t('share.err.invalid'))
    if (addr === (await ctx.pass.email().catch(() => '')).trim().toLowerCase()) return shown(t('share.err.own'))
    go.disabled = true; go.textContent = t('share.sending')
    let keepOff = false
    try {
      if (scope === 'item' && row) {
        const c = cmp?.ok && cmp.e.code !== 'invite_not_accepted'
          ? { keyFp: cmp.e.code === 'peer_key_changed' ? cmp.e.newKeyFp : cmp.e.keyFp, repinUserId: cmp.e.code === 'peer_key_changed' ? (true as const) : undefined }
          : undefined
        await ctx.pass.shareItem(vault.id, row.id, addr, role, c)
        cmp = undefined; drawCard()
        toast(t('share.sentItem', { name: nameOf(), email: addr }))
        waiting.hidden = false
        waiting.replaceChildren(h('b', {}, t('share.waiting', { email: addr })), h('small', {}, t('share.waiting.item', { name: nameOf() })))
      } else {
        await ctx.pass.invite(vault.id, addr, role)
        cmp = undefined; drawCard()
        toast(t('share.sentVault', { email: addr }))
        waiting.hidden = false
        waiting.replaceChildren(h('b', {}, t('share.waiting', { email: addr })), h('small', {}, t('share.waiting.vault')))
      }
      email.value = ''
      void drawPeople(true)
    } catch (x) {
      const pe = peerError(x)
      if (pe && pe.code !== 'invite_not_accepted') { cmp = { e: pe, email: addr, ok: false }; drawCard(); keepOff = true }
      else {
        const unknown = /unknown_recipient/.test((x as Error)?.message ?? '')
        shown(unknown ? t('share.err.unknownRecipient') : ctx.fail(x) || t('share.error'))
        // core took the parked share back: drop a row a poll may have drawn for it meanwhile
        if (unknown) void drawPeople(true)
      }
    }
    go.textContent = t('share.send')
    if (!keepOff) go.disabled = !!cmp && !cmp.ok
  })

  // Redraw only when the data changed, and never while a Verify or an approve card is open (it would collapse and drop focus).
  let lastKey = ''
  const openFp = new Set<string>()
  const approving = new Map<string, { e: PeerError; ok: boolean; inviteeId: string }>()
  const unknownPerson = () => t('share.unknownPerson')
  async function drawPeople(force = false) {
    let members: Member[] = []
    let pend: Invite[] = []
    try { members = await ctx.pass.members(vault.id, true) } catch { /* not shared yet */ }
    // the invites this vault sent (pass.invites() is the other direction: invites sent to me)
    if (canShare) try { pend = (await ctx.pass.vaultInvites?.(vault.id, true)) ?? [] } catch { /* no invites */ }
    // the item shares I made here (this item's only, when the dialog is for one item)
    let outs: OutgoingShare[] = []
    if (canShare) try { outs = ((await ctx.pass.myItemShares?.(true)) ?? []).filter((x) => x.vaultId === vault.id && (!p.itemId || x.itemId === p.itemId)) } catch { /* none */ }
    const key = JSON.stringify([members, pend, outs])
    if (!force && (key === lastKey || openFp.size || approving.size)) return
    lastKey = key
    if (force) openFp.clear()
    const kids: Node[] = []
    if (pend.length) kids.push(h('div', { class: 'shr-sec' }, t('share.pending')), ...pend.map((i) => pendingRow(i)))
    if (members.length) kids.push(h('div', { class: 'shr-sec' }, t('share.people')), ...members.map((m) => memberRow(m)))
    else if (!pend.length && !outs.length) kids.push(h('div', { class: 'shr-empty' }, t('share.noone')))
    if (outs.length) kids.push(h('div', { class: 'shr-sec' }, t('share.itemShares')), ...outs.map((x) => outRow(x)))
    people.replaceChildren(...kids)
  }
  const itemName = (id: string) => ctx.rows.find((r) => r.id === id)?.item.title || t('share.item')
  /** One item share I made: who, which item, the role, and Revoke. */
  function outRow(x: OutgoingShare): HTMLElement {
    const who = x.recipientEmail || unknownPerson()
    const btn = h('button', { class: 'link danger-text', type: 'button' }, t('share.revoke')) as HTMLButtonElement
    btn.addEventListener('click', async () => {
      btn.disabled = true
      try { await ctx.pass.revokeItemShare?.(x.shareId); toast(t('share.itemRevoked', { who })); void drawPeople(true) } catch (e) { btn.disabled = false; toast(ctx.fail(e) || t('share.error')) }
    })
    return h('div', { class: 'shr-member' }, h('div', { class: 'shr-row' },
      h('div', { class: 'shr-who' }, h('div', {}, who), h('small', {}, [itemName(x.itemId), roleLabel(x.role), x.status === 'pending' ? t('share.itemShares.pending') : ''].filter(Boolean).join(' · '))),
      h('div', { class: 'shr-acts' }, btn)))
  }
  function pendingRow(i: Invite): HTMLElement {
    const msg = i.state === 'accepted' ? t('share.pending.accepted') : i.state === 'ready' ? t('share.pending.ready') : t('share.pending.invited')
    const box = h('div', { class: 'shr-card-cmp', hidden: true })
    const approve = h('button', { class: 'primary sm', type: 'button', onclick: () => void run() }, t('share.approve')) as HTMLButtonElement
    function drawBox() {
      const a = approving.get(i.id)
      box.hidden = !a
      approve.disabled = !!a && !a.ok
      if (!a || a.e.code === 'invite_not_accepted') { box.replaceChildren(); return }
      const e = a.e
      const nm = i.email || t('share.thisPerson')
      box.replaceChildren(...(e.code === 'peer_key_changed'
        ? [h('div', { class: 'error', role: 'alert' }, h('b', {}, t('share.changed.title', { who: nm })), h('p', {}, t('share.changed.body')),
            h('small', {}, t('share.changed.old')), e.oldDigits ? groupsEl(e.oldDigits) : h('div', {}, t('share.changed.none')),
            h('small', {}, t('share.changed.new')), groupsEl(e.newDigits)),
          matchBox(t('share.changed.match'), (v) => { a.ok = v; approve.disabled = !v })]
        : [h('b', {}, t('share.card.title', { who: nm })), groupsEl(e.digits), h('small', {}, t('share.card.help')),
          matchBox(t('share.card.match'), (v) => { a.ok = v; approve.disabled = !v })]))
    }
    async function run() {
      const a = approving.get(i.id)
      approve.disabled = true
      try {
        const c = a?.ok && a.e.code !== 'invite_not_accepted'
          ? { keyFp: a.e.code === 'peer_key_changed' ? a.e.newKeyFp : a.e.keyFp, repinUserId: a.e.code === 'peer_key_changed' ? (a.inviteeId || true as const) : undefined }
          : undefined
        await ctx.pass.approveInvite(vault.id, i.id, i.email, c)
        approving.delete(i.id); toast(t('share.approved')); void drawPeople(true)
      } catch (x) {
        const pe = peerError(x)
        if (pe && pe.code !== 'invite_not_accepted') { approving.set(i.id, { e: pe, ok: false, inviteeId: i.inviteeId ?? '' }); drawBox() }
        else { approve.disabled = false; toast(ctx.fail(x) || t('share.error')) }
      }
    }
    drawBox()
    return h('div', { class: 'shr-pend' }, h('div', { class: 'shr-row' }, avatar(i.email || roleLabel(i.role), 28), h('div', { class: 'shr-who' }, h('div', {}, i.email || roleLabel(i.role)), h('small', {}, msg)),
      pill(t('share.pendingPill'), 'warn'),
      ...(i.state === 'accepted' && canShare ? [approve] : [])), box)
  }
  function memberRow(m: Member): HTMLElement {
    const fp = h('div', { class: 'shr-fp', hidden: true })
    const verify = async () => {
      if (!fp.hidden) { fp.hidden = true; openFp.delete(m.userId); return }
      fp.hidden = false; openFp.add(m.userId)
      fp.replaceChildren(h('small', {}, t('share.fp.loading')))
      try {
        const sf = await ctx.pass.fingerprint(m.userId)
        fp.replaceChildren(h('small', {}, t('share.fp.title', { who: who(m) })), groupsEl(sf.digits), h('small', {}, t('share.fp.help')))
      } catch (x) { fp.replaceChildren(h('div', { class: 'error' }, ctx.fail(x) || t('share.error'))) }
    }
    const mine = m.role === 'owner'
    const self = !!m.self || (mine && isOwner)
    const editable = canShare && !mine && !self && (isOwner || m.role !== 'manager')
    const acts: Node[] = self ? [] : [h('button', { class: 'link', type: 'button', onclick: () => void verify() }, t('share.verify'))]
    if (editable) {
      acts.unshift(roleSelect(['viewer', 'editor', 'manager'], m.role, t('share.roleFor', { who: who(m) }), async (r) => {
        try { await ctx.pass.setRole(vault.id, m.userId, r); toast(t('share.roleChanged')) } catch (x) { toast(ctx.fail(x) || t('share.error')); void drawPeople(true) }
      }))
      if (isOwner) acts.push(h('button', { class: 'link', type: 'button', onclick: () => confirmTransfer(m) }, t('share.transfer')))
      acts.push(h('button', { class: 'link danger-text', type: 'button', onclick: () => revokeDialog(m) }, t('share.revoke')))
    } else acts.unshift(h('span', { class: 'shr-chip' }, self && mine ? t('share.ownerYou') : roleLabel(m.role)))
    return h('div', { class: 'shr-member' }, h('div', { class: 'shr-row' }, avatar(m.email || who(m), 28),
      h('div', { class: 'shr-who' }, h('div', {}, self ? t('share.you') : who(m)), ...(m.email && !self ? [h('small', { class: 'mono' }, m.email)] : [])),
      h('div', { class: 'shr-acts' }, ...acts)), fp)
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
      try {
        const left = await ctx.pass.removeMember(vault.id, m.userId)
        d.close(); toast(t('share.revoked')); void drawPeople(true)
        if (left?.length) revokeItemsDialog(m, left)
      } catch (x) { er.hidden = false; er.textContent = ctx.fail(x) || t('share.error'); btn.disabled = false }
    })
  }
  /** After removing a member: their item shares from me are still live; offer to revoke them. */
  function revokeItemsDialog(m: Member, shares: OutgoingShare[]) {
    const er = h('div', { class: 'error', role: 'alert', hidden: true })
    const btn = h('button', { class: 'danger wide', type: 'button' }, t('share.items.revokeAll', { n: String(shares.length) }))
    const d = sub(t('share.items.title'), [h('h3', {}, t('share.items.q', { who: who(m), n: String(shares.length) })), h('p', {}, t('share.items.body')), er, btn,
      h('button', { class: 'wide', type: 'button', onclick: () => d.close() }, t('share.items.keep'))])
    btn.addEventListener('click', async () => {
      btn.disabled = true
      let failed = 0
      for (const x of shares) { try { await ctx.pass.revokeItemShare?.(x.shareId) } catch { failed++ } }
      if (failed) { er.hidden = false; er.textContent = t('share.items.partial', { n: String(failed) }); btn.disabled = false; void drawPeople(true); return }
      d.close(); toast(t('share.items.done')); void drawPeople(true)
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

  const title = titleFor()
  const body: Node[] = canShare ? [...(row ? [modeBox] : []), form, linkBox, people] : [h('p', { class: 'sub' }, t('share.noRights')), people]
  void drawPeople()
  // the other side accepts while this dialog is open: refresh the pending / people lists until the dialog is gone
  let mounted = false
  const poll = setInterval(() => {
    if (people.isConnected) { mounted = true; void drawPeople() } else if (mounted) clearInterval(poll)
  }, 2500)
  ovEl = dialog(title, body, close, canShare ? go : undefined)
  if (canShare && row) ovEl.querySelector('.dlg')?.append(linkFoot)
  return ovEl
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
    try { inv = await ctx.pass.invites(true); listed = true } catch { /* sharing not available */ }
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
    const sec = (title: string, ...rows: HTMLElement[]) => [h('div', { class: 'shr-sec' }, title), h('div', { class: 'group shr-card' }, ...rows)]
    const kids: Node[] = [h('h2', {}, t('share.shared')), h('p', { class: 'sub' }, t('share.shared.sub'))]
    const sender = (e?: string) => e || t('share.unknownSender')
    const txt = (title: string, sub: string) => h('div', { class: 'txt' }, h('span', { class: 't' }, title), h('span', { class: 's' }, sub))
    const chev = () => h('span', { class: 'chev' }, icon('chevron-right', 16))
    if (inv.length) kids.push(...sec(t('share.shared.invites'), ...inv.map((i) => h('div', { class: 'row shr-row' },
      h('span', { class: 'tile' }, icon('users', 16)),
      h('div', { class: 'txt' }, h('span', { class: 't' }, i.vaultName || t('share.vault')), h('span', { class: 's' }, [roleLabel(i.role), t('share.shared.from', { who: sender(i.email) }), ...(i.since ? [t('share.shared.since', { date: fmtDate(i.since, false) })] : [])].join(' · ')),
        h('div', { class: 'shr-acts' }, ...senderMarks(ctx, i.compared, i.acceptedHere ? i.inviterId : undefined, sender(i.email), () => void draw()))),
      i.state === 'pending'
        ? h('div', { class: 'shr-acts' },
          ...(ctx.pass.declineInvite ? [h('button', { class: 'sm', type: 'button', onclick: async () => { try { await ctx.pass.declineInvite?.(i.id); toast(t('share.declined')); void draw() } catch (x) { failMsg(x) } } }, t('share.decline'))] : []),
          h('button', { class: 'primary sm', type: 'button', onclick: async () => { try { await ctx.pass.acceptInvite(i.id); toast(t('share.accepted', { name: i.vaultName || t('share.vault') })); void draw() } catch (x) { failMsg(x) } } }, t('share.accept')))
        : pill(t(i.state === 'ready' && i.acceptedHere === false ? 'share.readyElsewhere' : 'share.waitOwner'))))))
    if (vaults.length) {
      kids.push(...sec(t('share.shared.vaults'), ...vaults.map((v) => {
        const n = items.filter((x) => x.vaultId === v.id).length
        return h('button', { class: 'row shr-row', type: 'button', onclick: () => void ctx.setVault(v) },
          h('span', { class: 'tile' }, icon('users', 16)),
          txt(v.name || t('share.vault'), [roleLabel(v.role), ...(n ? [t('share.shared.itemsCount', { n: String(n) })] : [])].join(' · ')),
          pill(roleLabel(v.role)), chev())
      })), h('p', { class: 'shr-help' }, t('share.leave.help')))
      for (const v of vaults) kids.push(h('div', { class: 'shr-leave' }, h('button', { class: 'danger-text', type: 'button', onclick: () => leave(v.id, v.name) }, t('share.leave', { name: v.name || t('share.vault') }))))
    }
    if (items.length) kids.push(...sec(t('share.shared.items'), ...items.map((x) => {
      const title = x.item?.title ?? ''
      const open = x.item ? () => openItem(x) : undefined
      const sub = x.item ? [t('share.shared.from', { who: sender(x.from) }), ...(x.since ? [t('share.shared.since', { date: fmtDate(x.since, false) })] : [])].join(' · ') : t('share.shared.noBody')
      const tile = h('span', { class: 'tile' }, (title.trim()[0] ?? '?').toUpperCase())
      const body = txt(title || t('share.shared.untitled'), sub)
      return h('div', { class: 'row shr-row' },
        open ? h('button', { class: 'shr-open', type: 'button', onclick: open }, tile, body) : h('div', { class: 'shr-open' }, tile, body),
        h('div', { class: 'shr-acts' }, ...senderMarks(ctx, x.compared, x.fromId, sender(x.from), () => void draw()), pill(roleLabel(x.role))), ...(open ? [chev()] : []))
    })))
    if (!inv.length && !vaults.length && !items.length) kids.push(h('div', { class: 'shr-empty' }, t('share.shared.empty')))
    root.replaceChildren(...kids)
  }
  /** A shared item, read-only: its fields as text (hidden ones behind Show). Editing happens in the owner's vault. */
  function openItem(x: SharedItem) {
    const it = x.item
    if (!it) return
    const fieldRow = (name: string, value: string, secret: boolean) => {
      const val = h('span', { class: 'shr-val' }, secret ? '••••••••' : value)
      const kids: Node[] = [h('small', {}, name), val]
      if (secret) {
        let shown = false
        kids.push(h('button', { class: 'link', type: 'button', onclick: (e: Event) => { shown = !shown; val.textContent = shown ? value : '••••••••'; (e.currentTarget as HTMLElement).textContent = shown ? t('share.hide') : t('share.show') } }, t('share.show')))
      }
      return h('div', { class: 'shr-field' }, ...kids)
    }
    const rows: Node[] = [h('p', { class: 'sub' }, t('share.readonly', { who: x.from || t('share.unknownSender') })),
      ...it.fields.filter((f) => f.value).map((f) => fieldRow(f.name, f.value, f.kind === 'hidden' || f.kind === 'pin' || f.kind === 'ssh_private')),
      ...it.urls.map((u) => fieldRow(t('share.url'), u, false))]
    if (it.notes) rows.push(fieldRow(t('share.notes'), it.notes, false))
    const o = dialog(it.title || t('share.shared.untitled'), rows, () => o.remove())
    document.body.append(o)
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
