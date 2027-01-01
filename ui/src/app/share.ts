// Sharing (PM-04d, PM-21..22): share a vault or an item by email, compare the fingerprint, roles, revoke with a password
// step-up, transfer ownership, and the "Shared with me" page. Every key and crypto step is behind PassApi (wasm).
import type { Ctx, Panel } from './ctx.ts'
import { mayWrite, onVaultChanged } from '../pass.ts'
import type { Invite, Member, OutgoingShare, PeerError, Role, SharedItem, Vault } from '../pass.ts'
import { peerError } from '../pass/share.ts'
import { h, icon, toast } from './dom.ts'
import { avatar, callout, confirmDialog, dialog, field, pill, segmented } from './ui.ts'
import { t } from '../i18n.ts'
import { travelNow } from './travel.ts'
import { fmtDate } from './format.ts'
import { isSecret, totpField } from './item.ts'
import { copyText } from './clipboard.ts'
import { createSendLink, revokeSendLink, OPENS } from './send.ts'
import { toggleSwitch } from './ui.ts'
import { isWrongPassword } from '../rate-limit.ts'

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
const AGAIN_MS = 1500
/** The first read of a page gets a second try before the page says that something could not be loaded. */
async function readFirst<T>(first: boolean, read: () => Promise<T>): Promise<T> {
  if (!first) return read()
  try { return await read() } catch { await new Promise((ok) => setTimeout(ok, AGAIN_MS)) }
  return read()
}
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
  const o = shrDialog(t('share.compare'), [h('h3', {}, t('share.card.title', { who })), digits, h('small', {}, t('share.compare.help')),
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
/** Asks, then runs it with `btn` off (marked, not `disabled`: it has the focus, and a second Enter must not land on the page).
 *  A failure brings the question back with the reason in front, so it cannot be missed.
 *  `page`: when it is gone (another page, locked) no question comes over what is there now. True when it was done. */
async function askAndRun(ctx: Ctx, page: HTMLElement, btn: HTMLButtonElement, q: { title: string; body: string; confirm: string; cancel?: string }, run: () => Promise<void>): Promise<boolean> {
  if (btn.hasAttribute('aria-disabled')) return false
  let reason = ''
  for (;;) {
    if (!await confirmDialog({ ...q, ...(reason ? { body: `${reason} ${q.body}`, confirm: t('share.again') } : {}), danger: true })) return false
    btn.setAttribute('aria-disabled', 'true')
    try { await run(); return true } catch (x) { reason = ctx.fail(x) || t('share.error') } finally { btn.removeAttribute('aria-disabled') }
    if (!page.isConnected) { toast(reason); return false }
  }
}
/** "Unverified" until the number was compared on this device; a button to compare when the sender's id is known. */
function senderMarks(ctx: Ctx, compared: boolean | undefined, userId: string | undefined, who: string, redraw: () => void): Node[] {
  return [
    ...(compared ? [] : [h('span', { class: 'shr-chip shr-unver' }, t('share.unverified'))]),
    ...(userId && !compared ? [h('button', { class: 'link', type: 'button', onclick: () => compareDialog(ctx, userId, who, redraw) }, t('share.compare'))] : []),
  ]
}

function shrDialog(title: string, body: Node[], close: () => void, submit?: HTMLButtonElement): HTMLElement {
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
  const open = ctx.vaults.find((v) => v.id === p.vaultId)
  if (!open) { queueMicrotask(() => ctx.go({ k: 'item' })); return h('div', {}) } // left, or hidden by travel mode: never the page of another vault
  const vault: Vault = open
  const row = p.itemId ? ctx.rows.find((r) => r.id === p.itemId) : undefined
  const canShare = vault.role === 'owner' || vault.role === 'manager'
  const may = mayWrite(ctx.plan)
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
  /** What the block above the buttons is about; each share makes a new one, so an answer that was asked before it says nothing about it. */
  let sent: { email: string; kind: 'item' | 'vault' } | undefined
  function drawSent() {
    waiting.hidden = !sent
    waiting.replaceChildren(...(!sent ? [] : sent.kind === 'item'
      ? [h('b', {}, t('share.sent.item', { email: sent.email })), h('small', {}, t('share.sent.itemSub'))]
      : [h('b', {}, t('share.waiting', { email: sent.email })), h('small', {}, t('share.waiting.vault'))]))
  }
  /** Nothing is left of it: the invite is approved or gone, the item was taken back. A row whose address is not known here may be it. */
  function sentIsOver(now: typeof sent): boolean {
    if (!now) return false
    const same = (email: string) => !email || email.trim().toLowerCase() === now.email
    return now.kind === 'vault' ? !pend?.some((i) => i.state !== 'ready' && same(i.email)) : !outs?.some((x) => x.itemId === p.itemId && same(x.recipientEmail))
  }
  const endSent = () => { if (sentIsOver(sent)) { sent = undefined; drawSent() } }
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
      if (!await confirmDialog({ title: t('send.revokeTitle'), body: t('send.revokeConfirm'), confirm: t('send.revoke'), cancel: t('share.cancel'), danger: true })) return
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
    sent = undefined; drawSent()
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
        sent = { email: addr, kind: 'item' }; drawSent()
      } else {
        await ctx.pass.invite(vault.id, addr, role)
        cmp = undefined; drawCard()
        toast(t('share.sentVault', { email: addr }))
        sent = { email: addr, kind: 'vault' }; drawSent()
      }
      email.value = ''
      void drawPeople(true)
    } catch (x) {
      const pe = peerError(x)
      if (pe && pe.code !== 'invite_not_accepted') { cmp = { e: pe, email: addr, ok: false }; drawCard(); keepOff = true }
      else {
        const unknown = /unknown_recipient/.test((x as Error)?.message ?? '')
        const keyEntry = /key_entry_protected/.test((x as Error)?.message ?? '')
        shown(unknown ? t('share.err.unknownRecipient') : keyEntry ? t('share.err.keyEntry') : ctx.fail(x) || t('share.error'))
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
  /** The address of the member with this user id in this vault; empty when none is known. */
  const memberEmail = (id: string) => members?.find((m) => m.userId === id)?.email ?? ''
  // What the last read that worked said; undefined = never read. A failed read keeps it: it does not mean nobody has access.
  let members: Member[] | undefined
  let pend: Invite[] | undefined = canShare ? undefined : []
  let outs: OutgoingShare[] | undefined = canShare ? undefined : []
  /** Revokes one item share. The server says 404 only when the share is gone: an earlier try worked and its answer was lost. */
  const revokeShare = async (shareId: string) => {
    try { await ctx.pass.revokeItemShare?.(shareId) } catch (e) { if (!/^\s*http 404\b/i.test((e as Error)?.message ?? '')) throw e }
    outs = outs?.filter((x) => x.shareId !== shareId)
    endSent()
  }
  let firstPeople = true
  async function drawPeople(force = false) {
    const first = firstPeople, about = sent
    firstPeople = false
    let answered = 0
    await Promise.all([
      readFirst(first, () => ctx.pass.members(vault.id, true)).then((r) => { members = r }).catch(() => undefined), // keeps the last read
      // the invites this vault sent (pass.invites() is the other direction: invites sent to me)
      ...(canShare ? [readFirst(first, async () => (await ctx.pass.vaultInvites?.(vault.id, true)) ?? []).then((r) => { pend = r; if (about?.kind === 'vault') answered++ }).catch(() => undefined)] : []),
      // the item shares I made here (this item's only, when the dialog is for one item)
      ...(canShare ? [readFirst(first, async () => (await ctx.pass.myItemShares?.(true)) ?? []).then((r) => {
        outs = r.filter((x) => x.vaultId === vault.id && (!p.itemId || x.itemId === p.itemId)); if (about?.kind === 'item') answered++
      }).catch(() => undefined)] : []),
    ])
    if (answered && about === sent) endSent()
    const key = JSON.stringify([members, pend, outs])
    if (!force && (key === lastKey || openFp.size || approving.size)) return
    lastKey = key
    if (force) openFp.clear()
    const kids: Node[] = []
    if (pend?.length) kids.push(h('div', { class: 'shr-sec' }, t('share.pending')), ...pend.map((i) => pendingRow(i)))
    if (members?.length) kids.push(h('div', { class: 'shr-sec' }, t('share.people')), ...members.map((m) => memberRow(m)))
    else if (members && pend && outs && !pend.length && !outs.length) kids.push(h('div', { class: 'shr-empty' }, t('share.noone')))
    if (outs?.length) kids.push(h('div', { class: 'shr-sec' }, t('share.itemShares')), ...outs.map((x) => outRow(x)))
    if (!members || !pend || !outs) kids.push(h('div', { class: 'error', role: 'alert' }, t('share.people.unread')))
    people.replaceChildren(...kids)
  }
  const itemName = (id: string) => ctx.rows.find((r) => r.id === id)?.item.title || t('share.item')
  /** One item share: who, which item, the role, and Revoke. */
  function outRow(x: OutgoingShare): HTMLElement {
    const manager = x.sharedBy ? memberEmail(x.sharedBy) : ''
    const who = x.recipientEmail || memberEmail(x.recipientId) || (manager ? t('share.itemShares.somebodyBy', { manager }) : t('share.itemShares.somebodyNew'))
    const sharedBy = manager ? t('share.itemShares.by', { who: manager }) : ''
    const btn = h('button', { class: 'link danger-text', type: 'button' }, t('share.revoke')) as HTMLButtonElement
    btn.addEventListener('click', async () => {
      const done = await askAndRun(ctx, people, btn, { title: t('share.revoke.q', { who }), body: t('share.revoke.body', { who, name: itemName(x.itemId) }), confirm: t('share.revoke.confirm') },
        () => revokeShare(x.shareId))
      if (!done) return
      toast(t('share.itemRevoked', { who })); void drawPeople(true)
    })
    return h('div', { class: 'shr-member' }, h('div', { class: 'shr-row' },
      h('div', { class: 'shr-who' }, h('div', {}, who), h('small', {}, [itemName(x.itemId), roleLabel(x.role), x.status === 'pending' ? t('share.itemShares.pending') : '', sharedBy].filter(Boolean).join(' · '))),
      h('div', { class: 'shr-acts' }, btn)))
  }
  function pendingRow(i: Invite): HTMLElement {
    const msg = i.state === 'accepted' ? t('share.pending.accepted') : i.state === 'ready' ? t('share.pending.ready') : t('share.pending.invited')
    const box = h('div', { class: 'shr-card-cmp', hidden: true })
    const takeBack = h('button', { class: 'link danger-text', type: 'button' }, t('share.invite.takeBack')) as HTMLButtonElement
    takeBack.addEventListener('click', async () => {
      const done = await askAndRun(ctx, people, takeBack, { title: t('share.invite.takeBack.q'), body: t('share.invite.takeBack.body'), confirm: t('share.invite.takeBack'), cancel: t('share.cancel') }, async () => {
        const cancel = (ctx.pass as unknown as { cancelInvite?: (vaultId: string, inviteId: string) => Promise<void> }).cancelInvite
        if (cancel) await cancel.call(ctx.pass, vault.id, i.id)
        else if (ctx.pass.declineInvite) await ctx.pass.declineInvite(i.id)
        else throw new Error(t('share.invite.takeBack.error'))
        pend = pend?.filter((x) => x.id !== i.id); endSent()
      })
      if (!done) return
      toast(t('share.invite.takeBack.done')); void drawPeople(true)
    })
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
        pend = pend?.map((x) => (x.id === i.id ? { ...x, state: 'ready' } : x)); endSent()
        approving.delete(i.id); toast(t('share.approved')); void drawPeople(true)
      } catch (x) {
        const pe = peerError(x)
        if (pe && pe.code !== 'invite_not_accepted') { approving.set(i.id, { e: pe, ok: false, inviteeId: i.inviteeId ?? '' }); drawBox() }
        else { approve.disabled = false; toast(ctx.fail(x) || t('share.error')) }
      }
    }
    drawBox()
    const manager = i.inviterId ? memberEmail(i.inviterId) : ''
    const title = i.email || (manager ? t('share.invite.by', { manager }) : t('share.invite.sent'))
    return h('div', { class: 'shr-pend' }, h('div', { class: 'shr-row' }, avatar(title, 28), h('div', { class: 'shr-who' }, h('div', {}, title), h('small', {}, msg)),
      pill(t('share.pendingPill'), 'warn'),
      ...(i.state === 'accepted' && canShare && may ? [approve] : []),
      ...(i.state === 'pending' && canShare && may ? [takeBack] : [])), box)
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
    const acts: Node[] = self || m.compared ? [] : [h('button', { class: 'link', type: 'button', onclick: () => void verify() }, t('share.verify'))]
    if (editable && may) {
      acts.unshift(roleSelect(['viewer', 'editor', 'manager'], m.role, t('share.roleFor', { who: who(m) }), async (r) => {
        try { await ctx.pass.setRole(vault.id, m.userId, r); members = members?.map((x) => (x.userId === m.userId ? { ...x, role: r } : x)); toast(t('share.roleChanged')) } catch (x) { toast(ctx.fail(x) || t('share.error')); void drawPeople(true) }
      }))
      if (isOwner) acts.push(h('button', { class: 'link', type: 'button', onclick: (e: Event) => void confirmTransfer(m, e.currentTarget as HTMLButtonElement) }, t('share.transfer')))
    } else acts.unshift(h('span', { class: 'shr-chip' }, self && mine ? t('share.ownerYou') : roleLabel(m.role)))
    if (editable) acts.push(h('button', { class: 'link danger-text', type: 'button', onclick: () => revokeDialog(m) }, t('share.revoke')))
    return h('div', { class: 'shr-member' }, h('div', { class: 'shr-row' }, avatar(m.email || who(m), 28),
      h('div', { class: 'shr-who' }, h('div', {}, self ? t('share.you') : who(m))),
      h('div', { class: 'shr-acts' }, ...acts)), fp)
  }

  /** A second dialog on top of this one; resolves nothing, calls `done` after success. */
  function sub(title: string, kids: Node[]): { close(): void } {
    const o = shrDialog(title, kids, () => o.remove())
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
    const say = (text: string) => { btn.disabled = false; if (!f.isConnected) return toast(text); er.hidden = false; er.textContent = text }
    f.addEventListener('submit', async (e) => {
      e.preventDefault()
      btn.disabled = true
      try { await ctx.pass.stepUp(pw.value) } catch (x) { return say(isWrongPassword(x) ? t('share.revoke.wrong') : ctx.fail(x) || t('share.error')) }
      if (!f.isConnected) return // closed while the password was checked: nothing is revoked
      try {
        let left = await ctx.pass.removeMember(vault.id, m.userId)
        // Nothing left, or that could not be read: only a list that comes says which.
        let unread = false
        if (!left?.length && ctx.pass.myItemShares) {
          try { left = ((await ctx.pass.myItemShares(true)) ?? []).filter((x) => x.vaultId === vault.id && x.recipientId === m.userId) } catch { unread = true }
        }
        members = members?.filter((x) => x.userId !== m.userId)
        d.close(); toast(unread ? t('share.items.unread', { who: who(m) }) : t('share.revoked')); void drawPeople(true)
        if (left?.length) void revokeItemsDialog(m, left)
      } catch (x) { say(ctx.fail(x) || t('share.error')) }
    })
  }
  /** After removing a member: their item shares from me are still live; offer to revoke them. */
  async function revokeItemsDialog(m: Member, shares: OutgoingShare[]): Promise<void> {
    if (!await confirmDialog({ title: t('share.items.q', { who: who(m), n: String(shares.length) }), body: t('share.items.body'), confirm: t('share.items.revokeAll', { n: String(shares.length) }), cancel: t('share.items.keep'), danger: true })) return
    const failed: OutgoingShare[] = []
    for (const x of shares) { try { await revokeShare(x.shareId) } catch { failed.push(x) } }
    void drawPeople(true)
    toast(failed.length ? t('share.items.partial', { n: String(failed.length) }) : t('share.items.done'))
    if (failed.length) return revokeItemsDialog(m, failed)
  }
  async function confirmTransfer(m: Member, btn: HTMLButtonElement) {
    const done = await askAndRun(ctx, people, btn, { title: t('share.transfer.q', { who: who(m), name: vault.name }), body: t('share.transfer.body'), confirm: t('share.transfer.confirm'), cancel: t('share.cancel') }, async () => {
      try { await ctx.pass.transferOwnership(vault.id, m.userId) } catch (x) {
        // The answer may have been lost on the way back: only a vault that is still mine was not transferred.
        await ctx.reloadVaults().catch(() => undefined)
        if ((ctx.vaults.find((v) => v.id === vault.id)?.role ?? 'owner') === 'owner') throw x
      }
    })
    if (!done) return
    toast(t('share.transferred'))
    await ctx.reloadVaults().catch(() => undefined)
    if (people.isConnected) close()
  }

  const title = titleFor()
  const body: Node[] = canShare && may ? [...(row ? [modeBox] : []), form, linkBox, people] : canShare ? [people] : [h('p', { class: 'sub' }, t('share.noRights')), people]
  void drawPeople()
  // the other side accepts while this dialog is open: refresh the pending / people lists until the dialog is gone
  let mounted = false
  const poll = setInterval(() => {
    if (people.isConnected) { mounted = true; void drawPeople() } else if (mounted) clearInterval(poll)
  }, 2500)
  ovEl = shrDialog(title, body, close, canShare && may ? go : undefined)
  if (canShare && may && row) ovEl.querySelector('.dlg')?.append(linkFoot)
  return ovEl
}

/** The shared item that is open. Of the module: the page behind it can be drawn anew while its dialog stays. */
let openShared: { shareId: string | undefined; name: string; el: HTMLElement } | undefined
/** `onInvites`: who shows this page wants to know the invites it last read. */
export function sharedPanel(ctx: Ctx, _panel?: Panel, onInvites?: (l: Invite[]) => void): HTMLElement {
  const root = h('div', { class: 'shr-page' })
  const failMsg = (x: unknown) => toast(ctx.fail(x) || t('share.error'))

  let first = true
  let waiting = new Set<string>()
  let busy = false
  let again = false
  let person = true // the next read is for the person (a press); false: the page looks again by itself, which is no activity
  /** One draw at a time; a draw asked for meanwhile (after Accept, Leave) runs right after, so nothing stale stays. */
  async function draw(self = false) {
    if (!self) person = true
    if (busy) { again = true; return }
    busy = true
    try { do { again = false; await drawNow() } while (again && root.isConnected) } finally { busy = false }
  }
  // What the last read that worked said; undefined = never read. A failed read keeps it.
  const say = (text: string) => {
    const el = h('div', { class: 'toast', role: 'status' }, text)
    document.body.append(el)
    setTimeout(() => el.remove(), 4000)
  }
  let inv: Invite[] | undefined
  let items: SharedItem[] | undefined
  const setInvites = (f: (l: Invite[]) => Invite[]) => { inv = inv && f(inv); if (inv) onInvites?.(inv) }
  const answering = new Set<string>() // invites with an answer on its way: a redraw meanwhile keeps their buttons off
  /** Accept or Decline of one invite: both wait while it runs. After a yes the list is drawn again. */
  const answer = (id: string, run: () => Promise<void>) => async (ev: Event) => {
    const row = (ev.currentTarget as HTMLElement).parentElement
    const both = [...(row?.querySelectorAll('button') ?? [])]
    answering.add(id)
    for (const b of both) b.disabled = true
    try { await run(); void draw() } catch (x) {
      answering.delete(id)
      failMsg(x)
      if (row?.isConnected) for (const b of both) b.disabled = false
      else void draw()
    }
  }
  async function drawNow() {
    const quiet = !person
    person = false
    const twice = first && ctx.plan?.state !== 'offline' // without a plan the refusal is the answer
    let listed = false
    try { inv = await readFirst(twice, () => ctx.pass.invites(true)); listed = true; onInvites?.(inv) } catch { /* keeps the last read */ }
    // invites() finishes an approved invite (the vault key is stored): the vault is new in the list then
    const finished = first || (listed && [...waiting].some((id) => !inv?.some((i) => i.id === id)))
    first = false
    if (listed) waiting = new Set((inv ?? []).filter((i) => i.state !== 'pending').map((i) => i.id))
    if (finished) {
      const had = ctx.vaults.length
      try { await ctx.reloadVaults() } catch { /* keeps the old list */ }
      if (ctx.vaults.length !== had) { ctx.drawAll(); if (!root.isConnected) return }
    }
    let itemsOk = false
    try {
      items = await readFirst(twice, () => ctx.pass.sharedItems(quiet))
      itemsOk = true
    } catch { /* keeps the last read */ }
    if (itemsOk) {
      if (openShared && !openShared.el.isConnected) openShared = undefined // a lock took the dialog away
      const current = openShared
      if (current && !(items ?? []).some((x) => x.shareId === current.shareId)) {
        openShared = undefined
        current.el.remove()
        say(t('share.shared.gone', { name: current.name }))
      }
    }
    const vaults = ctx.vaults.filter((v) => v.role !== 'owner')
    const senders = new Map<string, string>()
    await Promise.all(vaults.map(async (v) => { senders.set(v.id, await vaultSender(v.id)) }))
    const sec = (title: string, ...rows: HTMLElement[]) => [h('div', { class: 'shr-sec' }, title), h('div', { class: 'group shr-card' }, ...rows)]
    const kids: Node[] = [h('h2', {}, t('share.shared')), h('p', { class: 'sub' }, t('share.shared.sub'))]
    const sender = (e?: string) => e || t('share.unknownSender')
    const txt = (title: string, sub: string) => h('div', { class: 'txt' }, h('span', { class: 't' }, title), ...(sub ? [h('span', { class: 's' }, sub)] : []))
    const chev = () => h('span', { class: 'chev' }, icon('chevron-right', 16))
    if (inv?.length) kids.push(...sec(t('share.shared.invites'), ...inv.map((i) => h('div', { class: 'row shr-row shr-inv' },
      h('span', { class: 'tile' }, icon('users', 16)),
      h('div', { class: 'txt' }, h('span', { class: 't' }, i.vaultName || t('share.vault')), h('span', { class: 's' }, [roleLabel(i.role), t('share.shared.from', { who: sender(i.email) }), ...(i.since ? [t('share.shared.since', { date: fmtDate(i.since, false) })] : [])].join(' · ')),
        h('div', { class: 'shr-acts' }, ...senderMarks(ctx, i.compared, i.acceptedHere ? i.inviterId : undefined, sender(i.email), () => void draw()))),
      i.state === 'pending'
        ? h('div', { class: 'shr-acts' },
          ...(ctx.pass.declineInvite ? [h('button', { class: 'sm', type: 'button', disabled: answering.has(i.id), onclick: answer(i.id, async () => { await ctx.pass.declineInvite?.(i.id); setInvites((l) => l.filter((x) => x.id !== i.id)); toast(t('share.declined')) }) }, t('share.decline'))] : []),
          ...(mayWrite(ctx.plan) ? [h('button', { class: 'primary sm', type: 'button', disabled: answering.has(i.id), onclick: answer(i.id, async () => { await ctx.pass.acceptInvite(i.id); setInvites((l) => l.map((x) => (x.id === i.id ? { ...x, state: 'accepted', acceptedHere: true } : x))); toast(t('share.accepted', { name: i.vaultName || t('share.vault') })) }) }, t('share.accept'))] : []))
        : pill(t(i.state === 'ready' && i.acceptedHere === false ? 'share.readyElsewhere' : 'share.waitOwner'))))))
    if (vaults.length) {
      kids.push(...sec(t('share.shared.vaults'), ...vaults.map((v) => {
        const n = (items ?? []).filter((x) => x.vaultId === v.id).length
        const sender = senders.get(v.id) ?? ''
        const sub = sender ? t('share.shared.by', { address: sender }) : t('share.shared.withYou')
        return h('button', { class: 'row shr-row shr-vault', type: 'button', onclick: () => void ctx.setVault(v) },
          h('span', { class: 'tile' }, icon('users', 16)),
          txt(v.name || t('share.vault'), [sub, n ? t(n === 1 ? 'share.shared.itemsCount1' : 'share.shared.itemsCount', { n: String(n) }) : ''].filter(Boolean).join(' · ')),
          pill(roleLabel(v.role)), chev())
      })), h('p', { class: 'shr-help' }, t('share.leave.help')))
      for (const v of vaults) kids.push(h('div', { class: 'shr-leave' }, h('button', { class: 'danger-text', type: 'button', onclick: () => void leave(v.id, v.name) }, t('share.leave', { name: v.name || t('share.vault') }))))
    }
    if (items?.length) kids.push(...sec(t('share.shared.items'), ...items.map((x) => {
      const title = x.item?.title ?? ''
      const open = x.item ? () => openItem(x) : undefined
      const sub = x.item ? [t('share.shared.from', { who: sender(x.from) }), ...(x.since ? [t('share.shared.since', { date: fmtDate(x.since, false) })] : [])].join(' · ') : t('share.shared.noBody')
      const tile = h('span', { class: 'tile' }, (title.trim()[0] ?? '?').toUpperCase())
      const body = txt(title || t('share.shared.untitled'), sub)
      return h('div', { class: 'row shr-row' },
        open ? h('button', { class: 'shr-open', type: 'button', onclick: open }, tile, body) : h('div', { class: 'shr-open' }, tile, body),
        h('div', { class: 'shr-acts' }, ...senderMarks(ctx, x.compared, x.fromId, sender(x.from), () => void draw()), pill(roleLabel(x.role))), ...(open ? [chev()] : []))
    })))
    if (!inv || (!items && ctx.plan?.state !== 'offline')) kids.push(h('div', { class: 'error', role: 'alert' }, t('share.shared.unread')), h('button', { class: 'sm', type: 'button', onclick: () => void draw() }, t('share.again')))
    else if (items && !inv.length && !vaults.length && !items.length) kids.push(h('div', { class: 'shr-empty' }, t('share.shared.empty')))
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
    const one = (f: { name: string; value: string; kind: string }): Node => f.kind === 'otp' ? totpField(ctx, f.value, (c) => copyText(ctx.pass, c, f.name, true), f.name) : fieldRow(f.name, f.value, isSecret(f))
    const rows: Node[] = [h('p', { class: 'sub' }, t('share.readonly', { who: x.from || t('share.unknownSender') })),
      ...it.fields.filter((f) => f.value).map((f) => one(f)),
      ...(it.totp?.trim() ? [totpField(ctx, it.totp, (c) => copyText(ctx.pass, c, t('item.code'), true))] : []),
      ...(it.sections ?? []).flatMap((s) => s.fields.filter((f) => f.value).map((f) => one(f))),
      ...it.urls.map((u) => fieldRow(t('share.url'), u, false))]
    if (it.notes) rows.push(fieldRow(t('share.notes'), it.notes, false))
    const name = it.title || t('share.shared.untitled')
    const o = shrDialog(name, rows, () => {
      o.remove()
      if (openShared?.shareId === x.shareId) openShared = undefined
    })
    openShared = { shareId: x.shareId, name, el: o }
    document.body.append(o)
  }
  /** The owner's address for a shared vault, from its member list (empty when it is unknown). */
  async function vaultSender(id: string): Promise<string> {
    try { return (await ctx.pass.members(id, true)).find((m) => m.role === 'owner' && m.email.includes('@'))?.email ?? '' } catch { return '' }
  }
  /** PM-22n / PM-22p: the Leave sheet. The error stays in it as a red card; a lost connection leaves the outcome open. */
  function leaveDialog(nm: string, from: string, n: number | undefined, run: () => Promise<{ ok: true } | { ok: false; lost: boolean; reason: string }>): Promise<boolean> {
    return new Promise((resolve) => {
      let done = false
      const settle = (v: boolean) => { if (!done) { done = true; resolve(v) } }
      const row = (ic: string, title: string, sub: string) => h('div', { class: 'row shr-lv-row' }, h('span', { class: 'tile' }, icon(ic, 16)), h('div', { class: 'txt' }, h('span', { class: 't' }, title), h('span', { class: 's' }, sub)))
      const errT = h('b'), errB = h('span'), err = h('div', { class: 'callout bad shr-lv-err', role: 'alert', hidden: true }, icon('info', 16), h('div', {}, errT, errB))
      const cancel = h('button', { class: 'ghost sm', type: 'button' }, t('share.cancel')) as HTMLButtonElement
      const go = h('button', { class: 'danger sm', type: 'button' }, t('share.leave', { name: nm })) as HTMLButtonElement
      let d: { close(): void }
      cancel.addEventListener('click', () => { if (go.hasAttribute('aria-disabled')) return; settle(false); d.close() })
      go.addEventListener('click', async () => {
        if (go.hasAttribute('aria-disabled')) return
        go.setAttribute('aria-disabled', 'true'); cancel.setAttribute('aria-disabled', 'true')
        let r: { ok: true } | { ok: false; lost: boolean; reason: string }
        try { r = await run() } finally { go.removeAttribute('aria-disabled'); cancel.removeAttribute('aria-disabled') }
        if (r.ok) { settle(true); d.close(); return }
        errT.textContent = t('share.leave.errTitle', { name: nm })
        errB.textContent = r.lost ? t('share.leave.errLost') : `${r.reason} ${t('share.leave.errStay')}`
        err.hidden = false
        go.textContent = t('share.again')
        go.focus()
      })
      const body: Node[] = [
        ...(from ? [h('p', { class: 'sub shr-lv-sub' }, t('share.leave.shared', { who: from }))] : []),
        err,
        h('div', { class: 'group shr-lv-rows' },
          row('lock', t('share.leave.youLose'), n ? t('share.leave.noOpen', { n: String(n) }) : t('share.leave.noOpenAny')),
          row('users', from ? t('share.leave.keeps', { who: from }) : t('share.leave.keepsAll'), t('share.leave.stay')),
          row('trash', t('share.leave.removed'), t('share.leave.copy'))),
      ]
      d = dialog({ title: t('share.leave.q', { name: nm }), body, actions: [cancel, go], role: 'alertdialog', focusFirst: cancel, canClose: () => !go.hasAttribute('aria-disabled'), onClose: () => settle(false) })
    })
  }
  let asking = false // what is looked up before the question about leaving
  async function leave(id: string, name: string) {
    if (asking) return
    const nm = name || t('share.vault')
    const wasOpen = ctx.vault.id === id // reloadVaults falls back to another vault, so ask before it
    let from = ''
    asking = true
    try {
      from = await vaultSender(id)
      // Nobody could be read: travel mode may hide this vault, and then it can't be left. Say so before the question.
      if (!from && root.isConnected) {
        const read = await ctx.reloadVaults().then(() => true, () => false)
        if (read && !ctx.vaults.some((v) => v.id === id) && (await travelNow(ctx.pass))) {
          toast(t('share.leave.hidden'), 5000)
          return afterGone(wasOpen)
        }
      }
    } finally { asking = false }
    if (!root.isConnected) return // another page is open, or Pass is locked: no question with the name of a vault comes over it
    const n = items ? items.filter((x) => x.vaultId === id).length : undefined
    const done = await leaveDialog(nm, from, n || undefined, async () => {
      try { await ctx.pass.leaveVault(id); return { ok: true } as const } catch (x) {
        // The answer may have been lost on the way back: only a vault that is still in the list was not left.
        try { await ctx.reloadVaults() } catch { return { ok: false, lost: true, reason: '' } as const }
        // No answer, or a 5xx: the list may be the one this browser holds, so it says nothing about the leave.
        if (ctx.vaults.some((v) => v.id === id) && /^\s*(network\b|http 5\d\d\b)|failed to fetch|not responding/i.test(String((x as Error)?.message ?? x))) return { ok: false, lost: true, reason: '' } as const
        if (ctx.vaults.some((v) => v.id === id)) return { ok: false, lost: false, reason: ctx.fail(x) || t('share.error') } as const
        // Travel mode takes a vault out of the list too: that one was not left.
        const on = await travelNow(ctx.pass)
        if (on === undefined) return { ok: false, lost: true, reason: '' } as const
        if (on) return { ok: false, lost: false, reason: t('share.leave.hidden') } as const
        return { ok: true } as const
      }
    })
    if (!done) return
    toast(t('share.left', { name: nm }))
    await ctx.reloadVaults().catch(() => undefined)
    return afterGone(wasOpen)
  }
  /** A vault is out of the list (left, or hidden by travel mode): shows what is there now. `wasOpen`: it was the open one. */
  async function afterGone(wasOpen: boolean): Promise<void> {
    if (!ctx.vaults.length) return ctx.render()
    if (!wasOpen) return void draw()
    // the rows still belong to the vault that is gone: load the next one before drawing
    ctx.rows = []; ctx.sel = undefined
    await ctx.load()
    if (root.isConnected || !ctx.canLeave) ctx.drawAll() // never over an open editor
  }
  void draw()
  // the owner approves while this page is open: look again until nothing waits or the page is gone
  let mounted = false
  let misses = 0
  const stop = () => {
    clearInterval(poll)
    clearInterval(slow)
    document.removeEventListener('visibilitychange', onVis)
    offLive()
  }
  const poll = setInterval(() => {
    if (root.isConnected) { mounted = true; if (waiting.size) void draw(true) } else if (mounted || ++misses > 2) stop()
  }, 4000)
  const slow = setInterval(() => { if (root.isConnected) void draw(true) }, 60000)
  const offLive = onVaultChanged(() => { if (root.isConnected) void draw(true) })
  // Back on this page: what others shared, took back or approved meanwhile.
  const onVis = () => { if (root.isConnected && document.visibilityState === 'visible') void draw(true) }
  document.addEventListener('visibilitychange', onVis)
  return root
}
