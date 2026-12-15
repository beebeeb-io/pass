import { groupCode, TYPE_LABEL, usageKey } from '../list.ts'
import { t } from '../i18n.ts'
import type { Field, Item, ItemRow, PassApi, PasskeyRecord } from '../pass.ts'
import { attachmentsList } from './attachments.ts'
import type { Marked } from '../edit.ts'
import { copyText as copyTextRaw } from './clipboard.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, toast } from './dom.ts'
import { fmtDate, fmtDay as fmtDayMs } from './format.ts'
import { callout, confirmDialog, copyField, countdownRing, dialog, favTile, menu, pill, segmented, type MenuItem } from './ui.ts'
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
const MONO_KINDS = new Set(['hidden', 'pin', 'url', 'date', 'totp', 'ssh_private', 'ssh_public'])
const fmtDay = (s: string) => fmtDayMs(s) || s
/** Card field labels (PM-16) and the MM/YY expiry shown for a YYYY-MM value. */
const CARD_LABEL: Record<string, string> = { number: 'card.number', cvc: 'card.cvc', cvv: 'card.cvc', expiry: 'card.expiry', expires: 'card.expiry', cardholder: 'card.holder' }
export const cardLabel = (name: string): string => { const k = CARD_LABEL[name.trim().toLowerCase()]; return k ? t('item.' + k) : name }
export const fmtExpiry = (v: string): string => { const m = /^(\d{4})-(\d{2})/.exec(v.trim()); return m ? `${m[2]}/${m[1]!.slice(2)}` : v }
/** One dot per character, at most 16. */
export const maskDots = (v: string): string => '\u2022'.repeat(Math.min(16, Math.max(v.length, 1)))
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
  const copyText = (p: PassApi, text: string, label: string, secret = true) => { void p.recordUse(ctx.vault.id, r.id, usageKey(it), Date.now()); return copyTextRaw(p, text, label, secret) }
  const key = `${r.id}:${r.revision}`
  if (shown !== key) { revealed.clear(); provenFor = ''; shown = key }
  const rid = (id: string) => `${key}:${id}`

  const askBox = h('div', { class: 'ask-slot' })
  let askOn = false
  let askAlways = false // askMasterKey 'always': the proof counts for one reveal only
  let proofOnce = false
  void Promise.resolve(pass.getSetting('askReveal')).then((v) => { askOn = !!v }, () => undefined)
  void Promise.resolve(pass.getSetting('askMasterKey')).then((v) => { askAlways = v === 'always' }, () => undefined)
  /** "Ask before revealing": the eye of copyField is held back until the PIN or password matched, then clicked again. */
  const guardEye = (root: HTMLElement) => {
    const eye = root.querySelector('.cf-eye') as HTMLElement | null
    if (!eye) return
    eye.addEventListener('click', (e) => {
      if (proofOnce) { proofOnce = false; return }
      if (eye.getAttribute('aria-pressed') === 'true' || !askOn || (!askAlways && provenFor === key)) return
      e.stopImmediatePropagation(); e.stopPropagation()
      void ask(() => eye.click())
    }, true)
  }
  const ask = async (then: () => void) => {
    const pin = (await pass.lockInfo().catch(() => ({ pin: false }))).pin
    const input = h('input', { type: 'password', autocomplete: 'off', 'aria-label': t(pin ? 'item.ask.pin' : 'item.ask.password'), placeholder: t(pin ? 'item.ask.pin' : 'item.ask.password') }) as HTMLInputElement
    const err = h('div', { class: 'error' })
    err.hidden = true
    const go = async () => {
      if (await proof(pass, input.value)) { if (askAlways) proofOnce = true; else provenFor = key; askBox.replaceChildren(); then() } else { err.textContent = t('item.ask.bad'); err.hidden = false; input.value = '' }
    }
    input.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Enter') void go() })
    askBox.replaceChildren(h('div', { class: 'ask', role: 'group' }, h('div', { class: 't' }, t('item.ask.title')), input,
      h('button', { class: 'primary', type: 'button', onclick: () => void go() }, t('item.ask.ok')),
      h('button', { class: 'link', type: 'button', onclick: () => askBox.replaceChildren() }, t('item.ask.cancel')), err))
    input.focus()
  }

  const isCard = it.type === 'card'
  /** What the field shows (the copy always takes the stored value). */
  const shownValue = (f: Field): string => {
    if ((f.kind === 'month' || f.kind === 'date') && isCard && /expir/i.test(f.name)) return fmtExpiry(f.value)
    if (it.type === 'identity' && f.kind === 'multiline' && /address/i.test(f.name)) return f.value.split('\n').join(', ')
    if (f.kind === 'date') return fmtDay(f.value)
    return f.value
  }
  const secretish = (f: Field) => isSecret(f) || (isCard && /^(number|cvc|cvv)$/i.test(f.name.trim()))
  const label = (f: Field) => isCard ? cardLabel(f.name) : /^birth ?date$/i.test(f.name.trim()) ? t('item.dob') : f.name
  const openBtn = (href: string) => h('button', { class: 'cf-btn cf-open', type: 'button', title: t('item.openLink', { url: href }), 'aria-label': t('item.openLink', { url: href }), onclick: (e: Event) => { e.stopPropagation(); window.open(href, '_blank', 'noopener,noreferrer') } }, icon('link-out', 17))
  const cf = (o: { icon: string; label: string; value: string; copy?: string; secret?: boolean; mono?: boolean; multi?: boolean; sensitive?: boolean; actions?: HTMLElement[] }): HTMLElement => {
    const root = copyField({ icon: o.icon, label: o.label, value: o.value, secret: o.secret, mono: o.mono, actions: o.actions,
      onCopy: () => copyText(pass, o.copy ?? o.value, o.label, !!o.sensitive) })
    if (o.multi) root.setAttribute('data-multi', '1')
    guardEye(root)
    return root
  }
  const iconFor = (f: Pick<Field, 'kind' | 'name'> & { value?: string }) => /^user ?name$/i.test(f.name.trim()) ? (/^[^@\s]+@[^@\s]+$/.test(f.value ?? '') ? 'mail' : 'user') : /expir/i.test(f.name) ? 'calendar' : isCard && /^number$/i.test(f.name.trim()) ? 'card' : (Object.hasOwn(KIND_ICON, f.kind) ? KIND_ICON[f.kind]! : 'user')
  const field = (f: Field): HTMLElement => {
    const secret = secretish(f)
    const multi = f.kind === 'multiline' || f.kind === 'ssh_private' || f.kind === 'ssh_public'
    const href = f.kind === 'url' ? safeHref(f.value) : undefined
    return cf({ icon: f.kind === 'ssh_private' ? 'lock' : isCard && /cvc|cvv/i.test(f.name) ? 'lock' : /password/i.test(f.name) && f.kind === 'hidden' ? 'key' : iconFor(f), label: label(f), value: shownValue(f), copy: f.value, secret,
      mono: MONO_KINDS.has(f.kind) || (isCard && /expir/i.test(f.name)), multi, sensitive: secret, actions: href ? [openBtn(href)] : [] })
  }
  const plain = (_id: string, name: string, value: string, multi = false, sensitive = false): HTMLElement => cf({ icon: multi ? 'note' : 'user', label: name, value, multi, sensitive })
  const website = (u: string): HTMLElement => {
    const href = safeHref(u)
    return cf({ icon: 'globe', label: t('item.website'), value: u, mono: false, actions: href ? [openBtn(href)] : [] })
  }
  const pair = (...xs: HTMLElement[]) => xs.length > 1 ? h('div', { class: 'pair' }, ...xs) : xs[0]!

  const isSsh = it.type === 'ssh'
  const sshKeys = isSsh ? it.fields.filter((f) => f.kind === 'ssh_public' || f.kind === 'ssh_private' || SSH_FINGERPRINT.test(f.name)) : []
  const main = it.fields.filter((f) => !sshKeys.includes(f) && (f.value !== '' || isSsh))
  const sshOrder = [...sshKeys].sort((a, b) => rank(a) - rank(b))
  const ownsPrivate = sshKeys.some((f) => f.kind === 'ssh_private' && f.value)
  const canWrite = ctx.vault.role !== 'viewer'
  const trashed = !!it.trashed

  const code = it.totp ? totpField(ctx, it.totp, (c) => copyText(pass, c, t('item.code'), true)) : undefined
  const cardRows = (): HTMLElement[] => {
    // Expires and security code share one row (frame 21).
    const rows: (HTMLElement | undefined)[] = []
    const used = new Set<Field>()
    for (const f of main) {
      if (used.has(f)) continue
      if (/^(cvc|cvv)$/i.test(f.name.trim()) && main.some((x) => /expir/i.test(x.name))) continue
      if (isCard && /expir/i.test(f.name)) { const c = main.find((x) => /^(cvc|cvv)$/i.test(x.name.trim())); if (c) { used.add(c); rows.push(pair(field(f), field(c))); continue } }
      rows.push(field(f))
    }
    return rows.filter((x): x is HTMLElement => !!x)
  }
  const mainRows = isCard ? cardRows() : main.map(field)

  const noteField = (body: string): HTMLElement => { const n = cf({ icon: 'note', label: t('item.notes'), value: body, multi: true, sensitive: true }); n.firstElementChild?.remove(); n.classList.add('noic'); return n }
  const expLine = it.expires && it.type !== 'card' ? h('span', { class: isExpired(it.expires) ? 'warn' : '' }, t(isExpired(it.expires) ? 'item.expired' : 'item.expires', { date: fmtDay(it.expires) })) : undefined

  const shared = h('div', { class: 'who' })
  shared.hidden = true
  void loadWho(ctx, shared)

  const acts = actions(ctx, r)
  const share = () => ctx.go({ k: 'share', vaultId: ctx.vault.id, itemId: r.id })
  const edit = () => ctx.go({ k: 'edit', row: r, type: it.type })
  const all = [...it.fields, ...(it.sections ?? []).flatMap((s) => s.fields)]
  const copy = (name: string, v: string, secret = true) => () => void copyText(pass, v, name, secret)
  const user = all.find((f) => f.kind !== 'hidden' && /user|e-?mail|login/i.test(f.name) && f.value)
  const pw = all.find((f) => f.kind === 'hidden' && /pass/i.test(f.name) && f.value)
  const site = it.urls[0] ? safeHref(it.urls[0]) : undefined
  const groups = (): MenuItem[][] => [
    [{ label: t('item.act.history'), icon: 'history', run: () => ctx.go({ k: 'history', row: r }) },
      ...(canWrite && !trashed ? [{ label: t('item.act.send'), icon: 'send', run: () => { openSendFor(ctx.sel!); ctx.go({ k: 'send' }) } }, { label: t('item.move.to'), icon: 'vault', run: acts.move }] : [])],
    [...(user ? [{ label: t('item.copy', { name: t('item.username') }), icon: 'copy', run: copy(t('item.username'), user.value, false) }] : []),
      ...(pw ? [{ label: t('item.copy', { name: t('item.password') }), icon: 'copy', run: copy(t('item.password'), pw.value) }] : []),
      ...(it.totp ? [{ label: t('item.copyCode'), icon: 'copy', run: () => void ctx.pass.totp(it.totp!).then((c) => copyText(pass, c.code, t('item.code'), true)).catch((e) => toast(ctx.fail(e))) }] : []),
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
    h('div', { class: 'head' }, favTile(it, 64),
      h('div', { class: 'grow' }, h('h1', {}, it.title),
        h('div', { class: 'subline' }, ...(it.type === 'login' ? [icon('vault', 13), ctx.vault.name] : [(it.type === 'note' ? t('item.secureNote') : TYPE_LABEL[it.type] ?? it.type) + ', ' + ctx.vault.name]),
          ...(trashed ? [h('span', { class: 'pill warn' }, t('item.trashed'))] : []))),
      h('div', { class: 'hact' },
        ...(canWrite && !trashed ? [h('button', { class: 'secondary sm', type: 'button', onclick: edit }, icon('edit', 14), t('item.edit')), sqBtn('send', t('item.act.share'), share)] : []),
        moreBtn())),
    ...(isSsh && ownsPrivate && sshAlg(it) === 'ed25519' && Date.now() - it.created < 10 * 60_000 && (it as Marked).keyOrigin === 'generated'
      ? [callout({ tone: 'warn', icon: 'key', title: t('item.sshMade.title'), body: t('item.sshMade.body') })] : []),
    askBox,
    ...mainRows,
    ...(code && it.urls.length ? [pair(code, website(it.urls[0]!))] : code ? [code] : []),
    ...(code ? it.urls.slice(1) : it.urls).map(website),
    ...(sshOrder.length ? [h('div', { class: 'sec' }, t('item.sshKey'), ...(sshAlg(it) ? [pill(sshAlg(it)!)] : [])), ...sshOrder.map(field)] : []),
    ...(it.sections ?? []).flatMap((s) => [...(s.name ? [h('div', { class: 'sec' }, s.name)] : []), ...s.fields.filter((f) => f.value !== '').map(field)]),
    ...(it.passkeys?.length ? [...it.passkeys.flatMap((p) => passkeyRows(p, plain, website, !it.urls.length, !user)), callout({ tone: 'warn', icon: 'shield', title: t('item.passkey.stored.title'), body: t('item.passkey.stored.body') })] : []),
    ...(it.notes ? [noteField(it.notes)] : []),
    pickBlock(pass, ctx.vault.id, r, toast),
    attachmentsList(ctx, r),
    shared,
    cf({ icon: 'calendar', label: t('item.changed', { date: '' }).trim(), value: fmt(it.updated), mono: false }),
    h('p', { class: 'meta' }, h('span', {}, t('item.created', { date: fmt(it.created) })), ...(expLine ? [expLine] : [])),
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

/** One-time code as a copyField: the code text and the countdown ring update every second; a click copies the current code. */
function totpField(ctx: Ctx, secret: string, onCopy: (code: string) => Promise<void>): HTMLElement {
  const { pass } = ctx
  const ring = h('span', { class: 'ringwrap', role: 'timer' })
  const root = copyField({ icon: 'lock', label: t('item.code'), value: '', mono: true, actions: [ring],
    onCopy: async () => { const st = await pass.totp(secret); await onCopy(st.code) } })
  const vl = root.querySelector('.vl') as HTMLElement
  root.classList.add('totp')
  const tick = async () => {
    if (!root.isConnected && root.dataset.seen) return clearInterval(timer)
    root.dataset.seen = '1'
    try {
      const st = await pass.totp(secret)
      vl.textContent = groupCode(st.code)
      const rg = countdownRing(st.remaining, st.period)
      if (st.remaining <= 5) rg.classList.add('low')
      ring.setAttribute('aria-label', `${st.remaining}s`)
      ring.replaceChildren(rg as unknown as Node)
    } catch { vl.textContent = t('item.codeInvalid'); clearInterval(timer) }
  }
  const timer = setInterval(() => void tick(), 1000)
  void tick()
  return root
}
