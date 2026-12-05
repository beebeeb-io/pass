import { groupCode, TYPE_LABEL, usageKey } from '../list.ts'
import { t } from '../i18n.ts'
import type { Field, Item, ItemRow, PassApi, PasskeyRecord } from '../pass.ts'
import { attachmentsList } from './attachments.ts'
import type { Marked } from '../edit.ts'
import { copyText as copyTextRaw } from './clipboard.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, iconBtn, tile, toast } from './dom.ts'
import { fmtDate, fmtDay as fmtDayMs } from './format.ts'
import { callout, confirmDialog, dialog, menu, pill, segmented, type MenuItem } from './ui.ts'
import { pickBlock } from './pick.ts'
import { openSendFor } from './send.ts'

/** Hidden fields the user chose to show. The shell clears it when the selection changes or the app locks. */
export const revealed = new Set<string>()
/** Item the "Ask before revealing" proof was given for; reset when another item or revision is shown. */
let provenFor = ''
let shown = ''

const SSH_FINGERPRINT = /fingerprint/i

/** A website becomes a link only when it is http or https (a bare host gets https). Anything else stays plain text. */
export function safeHref(raw: string): string | undefined {
  const s = raw.trim()
  if (!s || /[\s<>"]/.test(s)) return undefined
  let u: URL
  try {
    if (/^[a-z][a-z0-9+.-]*:\/\//i.test(s)) u = new URL(s)
    else if (/^[a-z][a-z0-9+.-]*:/i.test(s) && !/^[^/:]+:\d+(\/|$)/.test(s)) return undefined // javascript:, data:, mailto:, file: ...
    else u = new URL(`https://${s}`)
  } catch { return undefined }
  return (u.protocol === 'http:' || u.protocol === 'https:') && u.hostname ? u.href : undefined
}

/** SVG dash offset for the TOTP ring: full ring at the start of the period, empty at the end. */
export function ringOffset(remaining: number, period: number, circ = 2 * Math.PI * 10): number {
  const p = period > 0 ? period : 30
  const f = Math.min(1, Math.max(0, remaining / p))
  return circ * (1 - f)
}

/** A field is masked until revealed: hidden, PIN and private-key kinds. */
export const isSecret = (f: Pick<Field, 'kind'>) => f.kind === 'hidden' || f.kind === 'pin' || f.kind === 'ssh_private'

export const isExpired = (expires: string | undefined, now = Date.now()) => {
  if (!expires) return false
  const ms = Date.parse(expires)
  return Number.isFinite(ms) && ms < now
}

const fmt = (ms: number) => fmtDate(ms)
const KIND_ICON: Record<string, string> = { email: 'mail', phone: 'phone', date: 'calendar', url: 'globe', hidden: 'lock', pin: 'lock', totp: 'clock', ssh_private: 'lock', ssh_public: 'key' }
/** Leading 16px icon by field kind (username by name). */
const lead = (f: Pick<Field, 'kind' | 'name'> & { value?: string }): HTMLElement =>
  h('span', { class: 'lead' }, icon(/^user ?name$/i.test(f.name.trim()) ? (/^[^@\s]+@[^@\s]+$/.test(f.value ?? '') ? 'mail' : 'user') : /expir/i.test(f.name) ? 'calendar' : (Object.hasOwn(KIND_ICON, f.kind) ? KIND_ICON[f.kind]! : 'user'), 16))
const MONO_KINDS = new Set(['hidden', 'pin', 'url', 'date', 'totp', 'ssh_private', 'ssh_public'])
const fmtDay = (s: string) => fmtDayMs(s) || s
/** Card field labels (PM-16) and the MM/YY expiry shown for a YYYY-MM value. */
const CARD_LABEL: Record<string, string> = { number: 'card.number', cvc: 'card.cvc', cvv: 'card.cvc', expiry: 'card.expiry', expires: 'card.expiry', cardholder: 'card.holder' }
export const cardLabel = (name: string): string => { const k = CARD_LABEL[name.trim().toLowerCase()]; return k ? t('item.' + k) : name }
export const fmtExpiry = (v: string): string => { const m = /^(\d{4})-(\d{2})/.exec(v.trim()); return m ? `${m[2]}/${m[1]!.slice(2)}` : v }
/** One dot per character, at most 16. */
export const maskDots = (v: string): string => '\u2022'.repeat(Math.min(16, Math.max(v.length, 1)))
const svg = (tag: string, attrs: Record<string, string>) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', tag)
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v)
  return e
}

/** "Ask before revealing": PIN when the device has one, else the account password. Resolves true when it matched. */
async function proof(pass: PassApi, secret: string): Promise<boolean> {
  try {
    if ((await pass.lockInfo()).pin) await pass.unlockWithPin(secret)
    else await pass.stepUp(secret)
    return true
  } catch { return false }
}

export function itemPanel(ctx: Ctx, r: ItemRow): HTMLElement {
  const { pass } = ctx
  const it = r.item
  const copyText = (p: PassApi, text: string, label: string) => { void p.recordUse(ctx.vault.id, r.id, usageKey(it), Date.now()); return copyTextRaw(p, text, label) }
  const key = `${r.id}:${r.revision}`
  if (shown !== key) { revealed.clear(); provenFor = ''; shown = key }
  const rid = (id: string) => `${key}:${id}`

  const askBox = h('div', { class: 'ask-slot' })
  const toggle = async (id: string) => {
    const k = rid(id)
    if (revealed.has(k)) { revealed.delete(k); return ctx.go({ k: 'item' }) }
    let on = false
    try { on = !!(await pass.getSetting('askReveal')) } catch { /* default off */ }
    if (!on || provenFor === key) { revealed.add(k); return ctx.go({ k: 'item' }) }
    const pin = (await pass.lockInfo().catch(() => ({ pin: false }))).pin
    const input = h('input', { type: 'password', autocomplete: 'off', 'aria-label': t(pin ? 'item.ask.pin' : 'item.ask.password'), placeholder: t(pin ? 'item.ask.pin' : 'item.ask.password') }) as HTMLInputElement
    const err = h('div', { class: 'error' })
    err.hidden = true
    const go = async () => {
      if (await proof(pass, input.value)) { provenFor = key; revealed.add(k); ctx.go({ k: 'item' }) } else { err.textContent = t('item.ask.bad'); err.hidden = false; input.value = '' }
    }
    input.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Enter') void go() })
    askBox.replaceChildren(h('div', { class: 'ask', role: 'group' }, h('div', { class: 't' }, t('item.ask.title')), input,
      h('button', { class: 'primary', type: 'button', onclick: () => void go() }, t('item.ask.ok')),
      h('button', { class: 'link', type: 'button', onclick: () => askBox.replaceChildren() }, t('item.ask.cancel')), err))
    input.focus()
  }

  const isCard = it.type === 'card'
  const valueNode = (f: Field, masked: boolean): Node => {
    if (masked) return h('div', { class: f.kind === 'ssh_private' ? 'v hint' : 'v masked' }, f.kind === 'ssh_private' ? t('item.hiddenUntil') : maskDots(f.value))
    if (f.kind === 'url') { const href = safeHref(f.value); if (href) return linkNode(href, f.value) }
    if ((f.kind === 'month' || f.kind === 'date') && isCard && /expir/i.test(f.name)) return h('div', { class: 'v mono' }, fmtExpiry(f.value))
    if (it.type === 'identity' && f.kind === 'multiline' && /address/i.test(f.name)) return h('div', { class: 'v' }, f.value.split('\n').join(', '))
    if (f.kind === 'date') return h('div', { class: 'v mono' }, fmtDay(f.value))
    return h('div', { class: 'v' + (MONO_KINDS.has(f.kind) ? ' mono' : '') + (f.kind === 'multiline' || f.kind === 'ssh_private' || f.kind === 'ssh_public' ? ' multi' : '') }, f.value)
  }
  const field = (f: Field): HTMLElement => {
    const secret = isSecret(f)
    const masked = secret && !revealed.has(rid(f.id))
    return h('div', { class: 'field' }, h('div', { class: 'k' }, isCard ? cardLabel(f.name) : /^birth ?date$/i.test(f.name.trim()) ? t('item.dob') : f.name), h('div', { class: 'box' }, lead(f),
      valueNode(f, masked),
      h('div', { class: 'actions' },
        ...(secret ? [iconBtn(masked ? 'eye' : 'eye-off', t(masked ? 'item.reveal' : 'item.hide'), () => void toggle(f.id))] : []),
        iconBtn('copy', t('item.copy', { name: f.name }), () => void copyText(pass, f.value, f.name)))))
  }
  const plain = (id: string, name: string, value: string, multi = false): HTMLElement =>
    h('div', { class: 'field' }, h('div', { class: 'k' }, name), h('div', { class: 'box' }, lead({ kind: 'text', name }),
      h('div', { class: 'v' + (multi ? ' multi' : '') }, value),
      h('div', { class: 'actions' }, iconBtn('copy', t('item.copy', { name }), () => void copyText(pass, value, name)))))
  const website = (u: string): HTMLElement => {
    const href = safeHref(u)
    return h('div', { class: 'field' }, h('div', { class: 'k' }, t('item.website')), h('div', { class: 'box' },
      h('span', { class: 'lead' }, icon('globe', 16)), href ? linkNode(href, u) : h('div', { class: 'v mono' }, u),
      h('div', { class: 'actions' }, ...(href ? [iconBtn('link', t('item.openLink', { url: href }), () => void window.open(href, '_blank', 'noopener,noreferrer'))] : []), iconBtn('copy', t('item.copy', { name: t('item.website') }), () => void copyText(pass, u, t('item.website'))))))
  }

  const isSsh = it.type === 'ssh'
  const sshKeys = isSsh ? it.fields.filter((f) => f.kind === 'ssh_public' || f.kind === 'ssh_private' || SSH_FINGERPRINT.test(f.name)) : []
  const main = it.fields.filter((f) => !sshKeys.includes(f) && (f.value !== '' || isSsh))
  const sshOrder = [...sshKeys].sort((a, b) => rank(a) - rank(b))
  const ownsPrivate = sshKeys.some((f) => f.kind === 'ssh_private' && f.value)
  const canWrite = ctx.vault.role !== 'viewer'
  const trashed = !!it.trashed

  const code = it.totp ? h('div', { class: 'field' }, h('div', { class: 'k' }, t('item.code')), h('div', { class: 'box' }, totpLive(ctx, it.totp, () => void ctx.pass.recordUse(ctx.vault.id, r.id, usageKey(it), Date.now())))) : undefined
  const cardNumber = (f: Field) => it.type === 'card' && f.name.trim().toLowerCase() === 'number' && f.kind !== 'hidden'
  const fieldOrCard = (f: Field) => {
    if (!cardNumber(f)) return field(f)
    const digits = f.value.replace(/\D/g, '')
    const k = rid(f.id), on = revealed.has(k)
    return h('div', { class: 'field' }, h('div', { class: 'k' }, cardLabel(f.name)), h('div', { class: 'box' }, h('span', { class: 'lead' }, icon('card', 16)),
      h('div', { class: 'v mono' }, on || !digits ? f.value : t('item.maskedCard', { last4: digits.slice(-4) })),
      h('div', { class: 'actions' }, iconBtn(on ? 'eye-off' : 'eye', t(on ? 'item.hide' : 'item.reveal'), () => void toggle(f.id)),
        iconBtn('copy', t('item.copy', { name: f.name }), () => void copyText(pass, f.value, f.name)))))
  }

  const expLine = it.expires && it.type !== 'card' ? h('span', { class: isExpired(it.expires) ? 'warn' : '' }, t(isExpired(it.expires) ? 'item.expired' : 'item.expires', { date: fmtDay(it.expires) })) : undefined

  const shared = h('div', { class: 'who' })
  shared.hidden = true
  void loadWho(ctx, shared)

  const acts = actions(ctx, r)
  const share = () => ctx.go({ k: 'share', vaultId: ctx.vault.id, itemId: r.id })
  const edit = () => ctx.go({ k: 'edit', row: r, type: it.type })
  const all = [...it.fields, ...(it.sections ?? []).flatMap((s) => s.fields)]
  const copy = (name: string, v: string) => () => void copyText(pass, v, name)
  const user = all.find((f) => f.kind !== 'hidden' && /user|e-?mail|login/i.test(f.name) && f.value)
  const pw = all.find((f) => f.kind === 'hidden' && /pass/i.test(f.name) && f.value)
  const site = it.urls[0] ? safeHref(it.urls[0]) : undefined
  const groups = (): MenuItem[][] => [
    [{ label: t('item.act.history'), icon: 'history', run: () => ctx.go({ k: 'history', row: r }) },
      ...(canWrite && !trashed ? [{ label: t('item.act.send'), icon: 'send', run: () => { openSendFor(ctx.sel!); ctx.go({ k: 'send' }) } }, { label: t('item.move.to'), icon: 'vault', run: acts.move }] : [])],
    [...(user ? [{ label: t('item.copy', { name: t('item.username') }), icon: 'copy', run: copy(t('item.username'), user.value) }] : []),
      ...(pw ? [{ label: t('item.copy', { name: t('item.password') }), icon: 'copy', run: copy(t('item.password'), pw.value) }] : []),
      ...(it.totp ? [{ label: t('item.copyCode'), icon: 'copy', run: () => void ctx.pass.totp(it.totp!).then((c) => copyText(pass, c.code, t('item.code'))).catch((e) => toast(ctx.fail(e))) }] : []),
      ...(site ? [{ label: t('item.openSite'), icon: 'link-out', run: () => { window.open(site, '_blank', 'noopener,noreferrer') } }] : [])],
    ...(canWrite && !trashed && it.passkeys?.length ? [it.passkeys.map((p) => ({ label: `${t('item.passkey.delete')} (${p.rp_id})`, icon: 'trash', danger: true, run: () => void deletePasskey(ctx, r, p) }))] : []),
    ...(canWrite && !trashed ? [[{ label: t('item.act.trash'), icon: 'trash', danger: true, run: acts.trash }]] : []),
  ]
  const sqBtn = (name: string, label: string, on: () => void) =>
    h('button', { class: 'secondary sm sq', type: 'button', title: label, 'aria-label': label, onclick: on }, icon(name, 14)) as HTMLButtonElement
  const moreBtn = () => {
    const b = sqBtn('more', t('item.more'), () => {})
    b.classList.add('more'); b.setAttribute('aria-haspopup', 'menu')
    b.addEventListener('click', () => { menu(b, groups(), t('item.more')) })
    return b
  }

  return h('article', { class: 'item' },
    h('div', { class: 'navrow' },
      h('button', { class: 'navback', type: 'button', onclick: () => (document.querySelector('.detail .backbtn') as HTMLElement | null)?.click() }, icon('chevron-right', 18), t('item.vault')),
      h('span', { class: 'navspace' }),
      ...(canWrite && !trashed ? [sqBtn('send', t('item.act.share'), share)] : []),
      moreBtn(),
      ...(canWrite && !trashed ? [h('button', { class: 'navedit', type: 'button', onclick: edit }, t('item.edit'))] : [])),
    h('div', { class: 'head' }, tile(it, true),
      h('div', { class: 'grow' }, h('h1', {}, it.title),
        h('div', { class: 'chips' }, h('span', { class: 'pill' }, it.type === 'note' ? t('item.secureNote') : TYPE_LABEL[it.type] ?? it.type),
          h('span', { class: 'pill' }, icon('lock', 11), ctx.vault.name), ...(trashed ? [h('span', { class: 'pill warn' }, t('item.trashed'))] : []))),
      h('div', { class: 'hact' },
        ...(canWrite && !trashed ? [h('button', { class: 'secondary sm', type: 'button', onclick: share }, icon('send', 14), t('item.act.share')),
          h('button', { class: 'secondary sm', type: 'button', onclick: edit }, icon('edit', 14), t('item.edit')),
          sqBtn('trash', t('item.act.trash'), acts.trash)] : []),
        moreBtn())),
    ...(isSsh && ownsPrivate && sshAlg(it) === 'ed25519' && Date.now() - it.created < 10 * 60_000 && (it as Marked).keyOrigin === 'generated'
      ? [callout({ tone: 'warn', icon: 'key', title: t('item.sshMade.title'), body: t('item.sshMade.body') })] : []),
    askBox,
    ...main.map(fieldOrCard),
    ...(code ? [code] : []),
    ...it.urls.map(website),
    ...(sshOrder.length ? [h('div', { class: 'sec' }, t('item.sshKey'), ...(sshAlg(it) ? [pill(sshAlg(it)!)] : [])), ...sshOrder.map(field)] : []),
    ...(it.sections ?? []).flatMap((s) => [...(s.name ? [h('div', { class: 'sec' }, s.name)] : []), ...s.fields.filter((f) => f.value !== '').map(field)]),
    ...(it.passkeys?.length ? [...it.passkeys.flatMap((p) => passkeyRows(p, plain, website, !it.urls.length, !user)), callout({ tone: 'warn', icon: 'shield', title: t('item.passkey.stored.title'), body: t('item.passkey.stored.body') })] : []),
    ...(it.notes ? (it.type === 'note' ? [h('div', { class: 'notebox' }, it.notes), h('p', { class: 'meta edited' }, t('item.edited', { date: fmt(it.updated) }))] : [plain('notes', t('item.notes'), it.notes, true)]) : []),
    pickBlock(pass, ctx.vault.id, r, toast),
    attachmentsList(ctx, r),
    shared,
    h('p', { class: 'meta' }, h('span', {}, t('item.created', { date: fmt(it.created) })), h('span', {}, t('item.changed', { date: fmt(it.updated) })), ...(expLine ? [expLine] : [])),
    h('p', { class: 'enc' }, icon('shield', 13), t('item.encrypted')),
    acts.slot)
}

const rank = (f: Field) => (f.kind === 'ssh_public' ? 0 : SSH_FINGERPRINT.test(f.name) ? 1 : 2)
function sshAlg(it: Item): string | undefined {
  const pub = it.fields.find((f) => f.kind === 'ssh_public')?.value.trim() ?? ''
  const a = /^(ssh-(ed25519|rsa)|ecdsa-sha2-nistp\d+)\b/.exec(pub)
  return a ? (a[2] === 'rsa' ? 'RSA' : a[2] ? 'ed25519' : 'ecdsa') : undefined
}

function linkNode(href: string, text: string): HTMLElement {
  return h('div', { class: 'v mono' }, h('a', { href, target: '_blank', rel: 'noopener noreferrer', title: t('item.openLink', { url: href }) }, text))
}

function passkeyRows(p: PasskeyRecord, plain: (id: string, name: string, value: string) => HTMLElement, website: (u: string) => HTMLElement, withSite: boolean, withUser: boolean): HTMLElement[] {
  const created = plain('pk-created', t('item.createdLabel'), fmt(p.created))
  created.querySelector('.lead')?.replaceChildren(icon('calendar', 16))
  return [...(withSite ? [website(p.rp_id)] : []), ...(withUser ? [plain('pk-user', t('item.username').replace(/^./, (c) => c.toUpperCase()), p.user_name)] : []), created]
}

async function deletePasskey(ctx: Ctx, r: ItemRow, p: PasskeyRecord): Promise<void> {
  if (!(await confirmDialog({ title: t('item.passkey.delete'), body: t('item.passkey.confirm', { site: p.rp_id }), confirm: t('item.passkey.delete'), danger: true }))) return
  try {
    await ctx.pass.saveItem(ctx.vault.id, r.id, { ...r.item, passkeys: (r.item.passkeys ?? []).filter((x) => x.id !== p.id), updated: Date.now() }, r.revision)
    toast(t('item.passkey.deleted'))
    await ctx.load(); ctx.drawAll()
  } catch (e) { toast(ctx.fail(e)) }
}

async function loadWho(ctx: Ctx, box: HTMLElement): Promise<void> {
  try {
    const m = await ctx.pass.members(ctx.vault.id)
    if (m.length < 2) return
    box.replaceChildren(h('div', { class: 'k' }, t('item.shared')), ...m.map((x) => h('div', {}, t('item.sharedRole', { email: x.email, role: x.role }))))
    box.hidden = false
  } catch { /* not shared, or offline: show nothing */ }
}

function actions(ctx: Ctx, r: ItemRow): { slot: HTMLElement; move: () => void; trash: () => void } {
  const slot = h('div', {})
  const move = () => {
    const others = ctx.vaults.filter((v) => v.id !== ctx.vault.id && v.role !== 'viewer')
    if (!others.length) return
    let to = others[0]!
    const pick = segmented({ label: t('item.move.to'), options: others.map((v) => ({ value: v.id, label: v.name })), value: to.id,
      onChange: (id) => { to = others.find((v) => v.id === id) ?? to } })
    const cancel = h('button', { class: 'ghost sm', type: 'button', onclick: () => d.close() }, t('item.cancel'))
    const ok = h('button', { class: 'primary sm', type: 'button', onclick: async () => {
      d.close()
      try { await ctx.pass.moveItem(ctx.vault.id, to.id, r.id); toast(t('item.move.done', { vault: to.name })); ctx.sel = undefined; await ctx.load(); ctx.drawAll() } catch (e) { toast(ctx.fail(e)) }
    } }, t('item.move.ok'))
    const d = dialog({ title: t('item.move.to'), body: [pick], actions: [cancel, ok] })
  }
  const trash = async () => {
    if (!await confirmDialog({ title: t('item.trash.title', { title: r.item.title }), body: t('item.trash.body'), confirm: t('item.trash.ok'), cancel: t('item.cancel'), danger: true })) return
    try { await ctx.pass.saveItem(ctx.vault.id, r.id, { ...r.item, trashed: Date.now(), updated: Date.now() }, r.revision); toast(t('item.trash.done')); ctx.sel = undefined; await ctx.load(); ctx.drawAll() } catch (e) { toast(ctx.fail(e)) }
  }
  return { slot, move, trash: () => void trash() }
}

function totpLive(ctx: Ctx, secret: string, onCopy?: () => void): HTMLElement {
  const { pass } = ctx
  const box = h('span', { class: 'live' })
  const C = 2 * Math.PI * 10
  const tick = async () => {
    if (!box.isConnected && box.dataset.seen) return clearInterval(timer)
    box.dataset.seen = '1'
    try {
      const st = await pass.totp(secret)
      const low = st.remaining <= 5
      const arc = svg('circle', { class: 'arc', cx: '11', cy: '11', r: '10', 'stroke-dasharray': String(C), 'stroke-dashoffset': String(ringOffset(st.remaining, st.period, C)) })
      const ring = svg('svg', { class: 'ring' + (low ? ' low' : ''), viewBox: '0 0 22 22', 'aria-hidden': 'true' })
      ring.append(svg('circle', { class: 'track', cx: '11', cy: '11', r: '10' }), arc)
      box.replaceChildren(h('span', { class: 'v mono code' }, groupCode(st.code)),
        iconBtn('copy', t('item.copyCode'), () => { onCopy?.(); void copyTextRaw(pass, st.code, t('item.code')) }),
        h('span', { class: 'ringwrap', role: 'timer', 'aria-label': `${st.remaining}s` }, ring as unknown as Node, h('span', { class: 'ring-n' + (low ? ' low' : '') }, String(st.remaining))))
    } catch { box.replaceChildren(h('span', { class: 'bad' }, t('item.codeInvalid'))); clearInterval(timer) }
  }
  const timer = setInterval(() => void tick(), 1000)
  void tick()
  return box
}
