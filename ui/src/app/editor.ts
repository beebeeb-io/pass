import { DEFAULT_GEN, isKeyEntry } from '../pass.ts'
import type { Field, FieldKind, Item, ItemRow, ItemType } from '../pass.ts'
import { adoptDraft, asTrashed, blankItem, CONFLICT_MSG, CUSTOM_KINDS, defaultFieldName, isDirty, moveInList, newField, newSection, normalizeUrl, NEW_TYPES, prepareItem, TEMPLATES, type Marked } from '../edit.ts'
import { t } from '../i18n.ts'
import { TYPE_LABEL } from '../list.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, iconBtn, toast } from './dom.ts'
import { callout, confirmDialog, dialog as uiDialog, editField, favTile, menu, segmented, strengthMeter } from './ui.ts'
import * as generator from './generator.ts'
import { strengthOf } from './generator.ts'
import { fmtSize, MAX_BYTES } from './attachments.ts'
import { copyText } from './clipboard.ts'
import { itemPanel } from './item.ts'
import { newIn, newVaults, notSaved, refusedByPlan } from './plan.ts'

type FieldList = { fields: Field[] }
const MASKED: FieldKind[] = ['hidden', 'pin', 'totp']
const KIND_ICON: Record<string, string> = { text: 'text', hidden: 'eye-off', url: 'link', email: 'mail', phone: 'phone', date: 'calendar', totp: 'clock' }
const TITLE_PH: Partial<Record<ItemType, string>> = { wifi: 'Home network', card: 'Studio card', passport: 'Passport', driver_licence: 'Driving licence', ssh: 'Production server', api_credential: 'Payments API', document: 'Contract' }
const typeGlyph = (k: ItemType) => ({ note: 'note', card: 'card', identity: 'identity', ssh: 'server', password: 'key', wifi: 'wifi', api_credential: 'code', document: 'file' } as Record<string, string>)[k] ?? 'text'
const MAIN_TYPES: ItemType[] = ['login', 'note', 'ssh', 'card', 'identity']
const MORE_TYPES: ItemType[] = ['password', 'wifi', 'api_credential', 'passport', 'driver_licence', 'document', 'custom']
const typeName = (k: ItemType) => k === 'ssh' ? t('editor.type.server') : TYPE_LABEL[k]
const sentence = (s: string) => /[A-Z]/.test(s.slice(1)) ? s : s.charAt(0).toLowerCase() + s.slice(1)
/** Icon and placeholder for a field input, from its kind and name. */
function fieldIcon(f: Field): string {
  const n = f.name.toLowerCase()
  if (f.kind === 'month' || f.kind === 'date') return 'calendar'
  if (f.kind === 'email' || /e-?mail/.test(n)) return 'mail'
  if (f.kind === 'phone' || /phone/.test(n)) return 'phone'
  if (/user|login/.test(n)) return 'user'
  if (/card number|number/.test(n)) return 'card'
  if (/host|server|domain/.test(n)) return 'server'
  if (f.kind === 'url') return 'globe'
  if (f.kind === 'hidden' || f.kind === 'pin' || /pass|secret|key/.test(n)) return 'lock'
  if (f.kind === 'totp') return 'qr'
  return 'text'
}
function fieldPh(f: Field): string | undefined {
  const n = f.name.toLowerCase()
  if (f.kind === 'pin') return t('editor.optional')
  if (/user/.test(n)) return t('editor.ph.user')
  if (f.kind === 'hidden' && /pass/.test(n)) return t('editor.ph.password')
  if (f.kind === 'url') return 'https://'
  if (f.kind === 'totp') return t('editor.totp.ph2')
  return undefined
}
const pad = (n: number) => String(n).padStart(2, '0')
const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
/** Stored 2028-09 shows as 09/28; stored 1990-08-17 shows as 17 Aug 1990. Both parse back; undefined means not a value. */
const expShow = (v: string) => { const m = /^(\d{4})-(\d{2})$/.exec(v); return m ? `${m[2]}/${m[1]!.slice(2)}` : v }
const expParse = (v: string): string | undefined => { const m = /^(\d{1,2})\s*\/\s*(\d{2}|\d{4})$/.exec(v.trim()); if (!m || +m[1]! < 1 || +m[1]! > 12) return; return `${m[2]!.length === 2 ? '20' + m[2] : m[2]}-${pad(+m[1]!)}` }
const dobShow = (v: string) => { const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(v); return m ? `${+m[3]!} ${MON[+m[2]! - 1]} ${m[1]}` : v }
const dobParse = (v: string): string | undefined => {
  const t = v.trim(), iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(t), txt = /^(\d{1,2})\s+([A-Za-z]{3})[a-z]*\.?\s+(\d{4})$/.exec(t)
  const y = iso ? +iso[1]! : txt ? +txt[3]! : 0, mo = iso ? +iso[2]! : txt ? MON.findIndex((x) => x.toLowerCase() === txt[2]!.toLowerCase()) + 1 : 0, d = iso ? +iso[3]! : txt ? +txt[1]! : 0
  const dt = new Date(Date.UTC(y, mo - 1, d))
  if (!y || !mo || dt.getUTCFullYear() !== y || dt.getUTCMonth() !== mo - 1 || dt.getUTCDate() !== d) return
  return `${y}-${pad(mo)}-${pad(d)}`
}
const SAVE_EDIT = 'Save' // frames 24 and 51 say "Save changes"; the e2e helpers find the button as ^Save$
const FIELD_LABEL: Record<string, string> = { 'card:Number': 'Card number', 'card:CVC': 'Security code', 'identity:Birth date': 'Date of birth' }

/** Per editor on the page. Weak: an editor that is gone (a save, a lock) takes its draft along. */
const unsaved = new WeakMap<Element, () => boolean>()
/** An item is being typed on this page and not saved yet. Never what was typed. */
export const typing = (): boolean => [...document.querySelectorAll('.editor')].some((el) => !!unsaved.get(el)?.())

/** Edit an item, or add one. `prefill` is a prefilled new item (e.g. from the generator). Draft rules live in edit.ts. */
export function editPanel(ctx: Ctx, row: ItemRow | undefined, type: ItemType, prefill?: Item): HTMLElement {
  // No editor for the "Beebeeb Pass" entry: whatever asked for it gets the item view.
  if (row && isKeyEntry(row.item)) return itemPanel(ctx, row)
  const { pass } = ctx
  const draft: Item = row ? structuredClone(row.item) : prefill ? structuredClone(prefill) : blankItem(type)
  draft.sections ??= []
  const standard = new Set<string>()
  const markStandard = () => { standard.clear(); for (const [name, kind] of TEMPLATES[draft.type]) { const f = draft.fields.find((x) => x.name === name && x.kind === kind && !standard.has(x.id)); if (f) standard.add(f.id) } }
  markStandard()
  const wifiDefault = () => { if (!row && draft.type === 'wifi') { const sec = draft.fields.find((f) => f.name === 'Security'); if (sec && !sec.value) sec.value = 'WPA2' } }
  wifiDefault()
  let base = JSON.stringify(draft)
  const dirty = () => pending.length > 0 || isDirty(JSON.parse(base) as Item, draft)
  const shown = new Set<string>()
  const bad = new Set<string>()
  let saving = false, confirm: '' | 'leave' | 'trash' | string = '', popFor = '', ssh = '', sshOwn = false, sshErr = '', sshSeq = 0, sshChecking = false
  let focusId = 'title', titleErr = '', urlErr = -1, urlMsg = '', adding = false, commitUrl: () => boolean = () => true
  let typedSite = '' // a website typed in the Add field, kept across a redraw
  let siteIn: HTMLInputElement | undefined // the Add field on screen
  // An item that exists is saved in the vault it was opened in, also when another one came on screen meanwhile (travel mode, a removed member).
  const home = ctx.vault
  let target = row ? home : newIn(ctx)
  // Files picked in this editor; uploaded right after the item is saved (a new item has no id before that).
  const pending: File[] = []
  const wrap = h('div', { class: 'editor' })
  unsaved.set(wrap, () => dirty() || (adding && !!siteIn?.value.trim()))
  const err = h('div', { class: 'error', hidden: true, role: 'alert' })
  const refused = h('div', { class: 'ed-refused', role: 'alert', hidden: true })
  const clearRefused = () => { refused.hidden = true; refused.replaceChildren() }
  const live = h('div', { class: 'sr', 'aria-live': 'polite' })
  const showErr = (msg: string, retry = msg === CONFLICT_MSG) => {
    err.replaceChildren(msg, ...(retry ? [h('button', { class: 'link', type: 'button', onclick: () => void reload() }, t('editor.reload'))] : []))
    err.removeAttribute('hidden')
  }
  // Reload after a refused save: the editor stays, on the item as it is now, with everything typed still in it.
  // An item deleted or moved away keeps the message and the form: saving it as a new one would bring it back.
  const reload = async () => {
    const old = row, vaultId = home.id
    await ctx.load()
    if (!old || !wrap.isConnected) return
    const latest = ctx.vault.id === vaultId ? ctx.rows.find((r) => r.id === old.id) : undefined
    if (!latest) return showErr(t('editor.reload.gone'))
    if (latest.revision === old.revision) return showErr(t('editor.reload.failed'), true)
    let clash = false
    try { const r = await pass.rebaseItem(draft, old.item, latest.item); adoptDraft(draft, r.item); clash = r.clash } catch (e) { showErr(ctx.fail(e)); return }
    row = latest
    base = JSON.stringify({ ...latest.item, sections: latest.item.sections ?? [] })
    // Moved to Trash elsewhere: Save puts it back in the vault, it never writes the edit into Trash.
    if (latest.item.trashed) { delete draft.trashed; showErr(t('editor.reload.trashed')) }
    else if (clash) showErr(t('editor.reload.clash')) // no Reload link: the latest version is taken over, Save works now
    else err.setAttribute('hidden', '')
    markStandard(); draw()
  }
  const onUnload = (ev: BeforeUnloadEvent) => { if (!wrap.isConnected) window.removeEventListener('beforeunload', onUnload); else if (dirty()) ev.preventDefault() }
  window.addEventListener('beforeunload', onUnload)
  const leave = () => { window.removeEventListener('beforeunload', onUnload); if (row) ctx.select(row.id); else ctx.go({ k: 'item' }) }

  const text = (value: string, on: (v: string) => void, attrs: Record<string, any> = {}) => {
    const i = h('input', { type: 'text', autocomplete: 'off', spellcheck: 'false', ...attrs })
    i.value = value
    i.addEventListener('input', () => on(i.value))
    return i
  }
  /** A form field: icon and label inside, a click edits, a copy icon while it holds a value; a message shows under it. */
  const ef = (o: { icon: string; label: string; input: HTMLInputElement | HTMLTextAreaElement; actions?: HTMLElement[] }) => {
    const msg = h('div', { class: 'error ed-err', role: 'alert', hidden: true })
    const el = editField({ ...o, onCopy: async () => { if (o.input.value) await copyText(pass, o.input.value, o.label) } })
    // The copy button is named "Copy" and described by the field's label, so a label lookup ("Title") still finds only the input.
    const cb = el.querySelector<HTMLElement>('button.cf-btn[title="Copy"]'), lb = el.querySelector('label')
    if (cb && lb) { lb.id ||= o.input.id + '-lb'; cb.setAttribute('aria-label', 'Copy'); cb.setAttribute('aria-describedby', lb.id) }
    return { el: h('div', { class: 'ed-ef' }, el, msg), setError: (m?: string) => { msg.textContent = m ?? ''; msg.hidden = !m; el.classList.toggle('bad', !!m) } }
  }
  // Health (frame 24): a password reused on other items shows its banner here, where it can be fixed.
  let reusedN = 0
  const pw0 = row?.item.fields.find((f) => f.kind === 'hidden' && /pass/i.test(f.name) && !/key/i.test(f.name))
  const openedId = row?.id
  if (openedId && pw0?.value) void pass.healthReport([ctx.vault.id]).then((r) => { const g = r.reused.find((x) => x.includes(openedId)); if (g && g.length > 1) { reusedN = g.length - 1; draw() } }).catch(() => undefined)
  const generateNew = async () => {
    const f = draft.fields.find((x) => canGenerate(x)); if (!f) return
    try { f.value = await pass.generate(DEFAULT_GEN); shown.add(f.id); reusedN = 0; draw() } catch (e) { showErr(ctx.fail(e)) }
  }
  const swap = (kind: ItemType) => { const d = blankItem(kind); d.title = draft.title; draft.type = kind; draft.fields = d.fields; wifiDefault(); markStandard(); ssh = ''; sshOwn = false; sshErr = ''; void sshOnOpen(); draw() }

  // SSH item: the key is made on this device when the form opens (PM-07k).
  const sshOnOpen = async () => {
    if (draft.type !== 'ssh' || row || sshOwn) return
    const priv = draft.fields.find((f) => f.kind === 'ssh_private'), pub = draft.fields.find((f) => f.kind === 'ssh_public'), fp = draft.fields.find((f) => f.name === 'Fingerprint')
    if (!priv || priv.value) return
    ssh = 'making'; draw()
    try {
      const k = await pass.sshKeygen(draft.title.trim() || 'beebeeb')
      priv.value = k.private; if (pub) pub.value = k.public; if (fp) fp.value = k.fingerprint
      ssh = 'done'
    } catch (e) { ssh = ''; showErr(ctx.fail(e)) }
    draw()
  }

  // "Use my own key": the pasted pair is parsed in core (algorithm, fingerprint, public key from a private-only paste).
  const sshF = () => ({ priv: draft.fields.find((f) => f.kind === 'ssh_private'), pub: draft.fields.find((f) => f.kind === 'ssh_public'), fp: draft.fields.find((f) => f.name === 'Fingerprint') })
  const sshBlocked = () => sshOwn && (sshChecking || !!sshErr || !(sshF().pub?.value.trim() || sshF().priv?.value.trim()))
  const sshSync = () => {
    const { pub, fp } = sshF()
    wrap.querySelector('.ed-ssh-err')?.replaceChildren(sshErr)
    const fi = fp && wrap.querySelector<HTMLInputElement>(`[data-fid="${CSS.escape(fp.id)}"]`); if (fi) fi.value = fp!.value
    const pi = pub && wrap.querySelector<HTMLTextAreaElement>(`[data-fid="${CSS.escape(pub.id)}"]`); if (pi && pi.value !== pub!.value && document.activeElement !== pi) pi.value = pub!.value
    const sb = wrap.querySelector<HTMLButtonElement>('button[type="submit"]'); if (sb && !saving) sb.disabled = sshBlocked()
  }
  const sshInspect = async () => {
    const { priv, pub, fp } = sshF(), me = ++sshSeq
    if (!priv || !pub || !fp) return
    if (!pub.value.trim() && !priv.value.trim()) { fp.value = ''; sshErr = ''; sshChecking = false; sshSync(); return }
    sshChecking = true; sshSync() // Save stays off until this check returns ok
    try {
      const r = await pass.sshInspect(pub.value, priv.value)
      if (me !== sshSeq) return
      fp.value = r.fingerprint; if (!pub.value.trim()) pub.value = r.public; sshErr = ''; sshChecking = false
    } catch { if (me !== sshSeq) return; sshChecking = false; fp.value = ''; sshErr = t(pub.value.trim() ? 'editor.ssh.badPublic' : 'editor.ssh.badPrivate') }
    sshSync()
  }
  const sshUseOwn = (own: boolean) => {
    sshOwn = own; sshErr = ''; sshChecking = false; ssh = ''; sshSeq++
    for (const f of draft.fields) if (f.kind === 'ssh_private' || f.kind === 'ssh_public' || f.name === 'Fingerprint') f.value = ''
    if (!own && row) { for (const f of draft.fields) { const o = row.item.fields.find((x) => x.id === f.id); if (o && (f.kind === 'ssh_private' || f.kind === 'ssh_public' || f.name === 'Fingerprint')) f.value = o.value } }
    else if (!own) void sshOnOpen()
    draw()
  }
  const sshOwnArea = (f: Field, label: string) => {
    const priv = f.kind === 'ssh_private'
    const a = h('textarea', { rows: priv ? '4' : '3', class: 'mono' + (priv && !shown.has(f.id) ? ' ed-ssh-mask' : ''), 'aria-label': label, 'data-fid': f.id, spellcheck: 'false', autocomplete: 'off', autocapitalize: 'off', placeholder: priv ? '-----BEGIN OPENSSH PRIVATE KEY-----' : 'ssh-ed25519 AAAA…' })
    if (priv) a.style.setProperty('-webkit-text-security', shown.has(f.id) ? 'none' : 'disc')
    a.value = f.value
    a.addEventListener('input', () => { f.value = a.value; void sshInspect() })
    return a
  }

  // ---- one field row ----
  const maskedParsed = (f: Field, show: (v: string) => string, parse: (v: string) => string | undefined, ph: string) => {
    const i = text(show(f.value), (v) => { const p = v.trim() ? parse(v) : ''; if (p === undefined) { bad.add(f.id); f.value = '' } else { bad.delete(f.id); f.value = p } }, { class: 'mono', placeholder: ph, 'aria-label': f.name, 'data-fid': f.id })
    i.addEventListener('blur', () => { const p = parse(i.value); if (p) i.value = show(p) })
    return i
  }
  const labelOf = (f: Field) => FIELD_LABEL[draft.type + ':' + f.name] ?? (f.name || defaultFieldName(f.kind))
  const valueInput = (f: Field): HTMLElement => {
    const set = (v: string) => { f.value = v }
    const label = labelOf(f)
    if (f.kind === 'multiline' && draft.type === 'identity' && !f.value.includes('\n')) return text(f.value, set, { 'aria-label': label, 'data-fid': f.id })
    if (f.kind === 'month') return maskedParsed(f, expShow, expParse, 'MM/YY')
    if (f.kind === 'date' && draft.type === 'identity') return maskedParsed(f, dobShow, dobParse, '17 Aug 1990')
    if (f.kind === 'multiline') { const a = h('textarea', { rows: '3', 'aria-label': label, autocomplete: 'off' }); a.value = f.value; a.addEventListener('input', () => set(a.value)); return a }
    if (sshOwn && (f.kind === 'ssh_private' || f.kind === 'ssh_public')) return sshOwnArea(f, label)
    if (f.kind === 'ssh_private' || f.kind === 'ssh_public') { const a = h('textarea', { rows: '3', readonly: true, class: 'mono', 'aria-label': label, autocomplete: 'off' }); a.value = f.value; return a }
    const masked = MASKED.includes(f.kind) && !shown.has(f.id)
    const type = masked ? 'password' : f.kind === 'date' ? 'date' : f.kind === 'email' ? 'email' : f.kind === 'phone' ? 'tel' : 'text'
    return text(f.value, set, { type, 'aria-label': label, 'data-fid': f.id, ...(fieldPh(f) ? { placeholder: fieldPh(f) } : {}), ...(f.kind === 'pin' ? { inputmode: 'numeric' } : {}) })
  }
  const canGenerate = (f: Field) => f.kind === 'hidden' && /pass/i.test(f.name) && !/key/i.test(f.name)
  const useValue = (f: Field) => (v: string) => { f.value = v; shown.add(f.id); popFor = ''; draw() }
  const popover = (f: Field) => {
    const p = (generator as unknown as { generatorPopover?: (c: Ctx, on: (pw: string) => void) => HTMLElement }).generatorPopover
    if (p) return p(ctx, useValue(f))
    return h('div', { class: 'ed-pop' }, h('button', { class: 'chip', type: 'button', onclick: async () => { try { useValue(f)(await pass.generate(DEFAULT_GEN)) } catch (e) { showErr(ctx.fail(e)) } } }, t('editor.generate')))
  }
  const meterFor = (f: Field, vi: HTMLElement) => {
    const box = h('div', { class: 'ed-meter' })
    let seq = 0
    const upd = async () => {
      const me = ++seq, v = f.value
      if (!v) { box.replaceChildren(); return }
      let bits = NaN
      try { bits = (await pass.strength(v)).bits } catch { /* no meter */ }
      if (me !== seq) return
      if (!Number.isFinite(bits)) { box.replaceChildren(); return }
      const st = strengthOf(bits)
      box.replaceChildren(strengthMeter(st.level as 1 | 2 | 3 | 4, t('generator.bits', { word: st.word, bits: Math.round(bits) })))
    }
    vi.addEventListener('input', () => { void upd() })
    void upd()
    return box
  }
  const fieldRow = (f: Field, list: FieldList, n: number): HTMLElement => {
    const custom = !standard.has(f.id)
    const label = labelOf(f)
    if (confirm === 'f:' + f.id) return h('div', { class: 'ed-field ed-confirm', role: 'alertdialog' }, h('div', { class: 't' }, t('editor.field.removeAsk', { name: label })),
      h('button', { class: 'danger', type: 'button', onclick: () => { list.fields.splice(list.fields.indexOf(f), 1); confirm = ''; draw() } }, t('editor.field.removeOk')),
      h('button', { class: 'link', type: 'button', 'data-fid': 'keep', onclick: () => keepIt() }, t('editor.field.keep')))
    const move = (to: number) => { moveInList(list.fields, n, to); live.textContent = t('editor.field.moved', { name: label, n: to + 1 }); focusId = 'h:' + f.id; draw() }
    const head = custom
      ? h('div', { class: 'ed-line' },
          (() => { const g = h('button', { class: 'ib grip', type: 'button', draggable: 'true', 'data-fid': 'h:' + f.id, title: t('editor.field.drag', { name: label }), 'aria-label': t('editor.field.drag', { name: label }) }, '⋮⋮')
            g.addEventListener('keydown', (ev) => { if (ev.key === 'ArrowUp' && n > 0) { ev.preventDefault(); move(n - 1) } else if (ev.key === 'ArrowDown' && n < list.fields.length - 1) { ev.preventDefault(); move(n + 1) } })
            g.addEventListener('dragstart', (ev) => { ev.dataTransfer?.setData('text/plain', f.id); ev.dataTransfer && (ev.dataTransfer.effectAllowed = 'move') })
            return g })(),
          text(f.name, (v) => { f.name = v }, { placeholder: t('editor.field.name'), 'aria-label': t('editor.field.rename'), class: 'ed-name' }),
          iconBtn('up', t('editor.field.up', { name: label }), () => move(n - 1)), iconBtn('down', t('editor.field.down', { name: label }), () => move(n + 1)),
          iconBtn('trash', t('editor.field.remove'), () => askRemove('f:' + f.id)))
      : undefined
    const lab = () => h('div', { class: 'ed-label' }, label)
    const masked = MASKED.includes(f.kind) || (sshOwn && f.kind === 'ssh_private')
    const newSsh = draft.type === 'ssh' && !row
    if (newSsh && !sshOwn && f.kind === 'ssh_private') return h('div', { class: 'ed-field', 'data-id': f.id }, head ?? lab(), h('div', { class: 'ed-hidden' }, icon('lock', 14), t('editor.ssh.hidden')))
    const eye = masked ? [iconBtn(shown.has(f.id) ? 'eye-off' : 'eye', shown.has(f.id) ? t('editor.hide') : t('editor.reveal'), () => { shown.has(f.id) ? shown.delete(f.id) : shown.add(f.id); draw() })] : []
    eye.forEach((b) => { b.classList.remove('ib'); b.classList.add('cf-btn') })
    const gen: HTMLElement[] = canGenerate(f) ? [h('button', { class: 'cf-btn gen', type: 'button', title: t('editor.generate'), 'aria-label': t('editor.generate'), 'aria-expanded': String(popFor === f.id), onclick: () => { popFor = popFor === f.id ? '' : f.id; draw() } }, icon('gen', 17))] : []
    if (draft.type === 'wifi' && f.name === 'Security') {
      const sg = segmented<string>({ label: label, value: f.value, onChange: (v) => { f.value = v }, options: ['WPA2', 'WPA3', 'None'].map((v) => ({ value: v, label: v })) })
      return h('div', { class: 'ed-field', 'data-id': f.id }, head ?? lab(), sg)
    }
    const vi = valueInput(f)
    const copyable = newSsh && !sshOwn && (f.kind === 'ssh_public' || f.name === 'Fingerprint')
    if (copyable && vi instanceof HTMLTextAreaElement) { const i = text(f.value, () => {}, { readonly: true, class: 'mono', 'aria-label': label }); return h('div', { class: 'ed-field', 'data-id': f.id }, ...(head ? [head] : []), ef({ icon: 'lock', label, input: i }).el) }
    if (copyable && vi instanceof HTMLInputElement) { vi.readOnly = true; vi.classList.add('mono') }
    if (sshOwn && f.name === 'Fingerprint' && vi instanceof HTMLInputElement) vi.readOnly = true
    const row2 = ef({ icon: fieldIcon(f), label, input: vi as HTMLInputElement | HTMLTextAreaElement, actions: [...gen, ...eye] }).el
    const el = h('div', { class: 'ed-field', 'data-id': f.id }, ...(head ? [head] : []), row2, ...(canGenerate(f) ? [meterFor(f, vi)] : []), ...(popFor === f.id ? [popover(f)] : []))
    el.addEventListener('dragover', (ev) => { if (custom) ev.preventDefault() })
    el.addEventListener('drop', (ev) => { const from = list.fields.findIndex((x) => x.id === ev.dataTransfer?.getData('text/plain')); if (custom && from >= 0) { ev.preventDefault(); const to = list.fields.indexOf(f); if (!standard.has(list.fields[from]!.id)) { focusId = 'h:' + list.fields[from]!.id; moveInList(list.fields, from, to); draw() } } })
    return el
  }

  // ---- add a field (PM-07h) then name it (PM-07p) ----
  let dlg: { close(): void } | undefined
  const closeDialog = () => { dlg?.close(); dlg = undefined }
  const nameDialog = (target: FieldList, kind: FieldKind) => {
    const name = text('', () => {}, { placeholder: t('editor.name.ph'), 'aria-label': t('editor.name.title') })
    const go = () => { const f = newField(kind, name.value.trim() || defaultFieldName(kind)); target.fields.push(f); focusId = f.id; closeDialog(); draw() }
    name.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') { ev.preventDefault(); go() } })
    dlg = uiDialog({ title: t('editor.name.title'), body: [name], focusFirst: name,
      actions: [h('button', { class: 'ghost sm', type: 'button', onclick: closeDialog }, t('editor.cancel')), h('button', { class: 'primary sm', type: 'button', onclick: go }, t('editor.name.ok'))] })
  }
  const addDialog = (target: FieldList) => {
    closeDialog()
    const rows = CUSTOM_KINDS.map((k) => h('button', { class: 'row', type: 'button', 'data-kind': k, onclick: () => { closeDialog(); nameDialog(target, k) } },
      h('span', { class: 'tile' }, icon(KIND_ICON[k] ?? 'text', 16)), h('span', { class: 'ed-kind-t' }, h('span', { class: 't' }, t(`editor.kind.${k}`)), h('span', { class: 's' }, t(`editor.kind.${k}.d`))), icon('chevron-right', 14)))
    dlg = uiDialog({ title: t('editor.add.title'), body: [h('div', { class: 'group ed-kinds' }, ...rows)], actions: [] })
  }

  const totpInput = () => {
    const g4 = (v: string) => v.replace(/[\s-]+/g, '').toUpperCase().replace(/(.{4})(?=.)/g, '$1 ')
    const show = (v: string) => {
      if (/^otpauth:\/\//i.test(v.trim())) { const m = /[?&]secret=([^&#]+)/i.exec(v); return m ? g4(decodeURIComponent(m[1]!)) : v }
      return /^[A-Za-z2-7\s-]+$/.test(v) ? g4(v) : v
    }
    let edited = false
    const i = text(show(draft.totp ?? ''), (v) => { edited = true; draft.totp = v }, { placeholder: t('editor.totp.ph2'), 'aria-label': t('editor.totp'), class: 'mono', type: shown.has('totp') ? 'text' : 'password' })
    i.addEventListener('blur', () => { if (edited) i.value = show(i.value) })
    return i
  }
  const draw = () => {
    // Any redraw (eye, generate, a new field, health) keeps a website that is typed but not added; a type without websites has no such field.
    if (draft.type === 'card' || draft.type === 'note' || (draft.type === 'ssh' && !row)) { adding = false; typedSite = '' }
    else if (adding && siteIn?.value.trim()) typedSite = siteIn.value.trim()
    const stdFields = draft.fields.filter((f) => standard.has(f.id)), custom = draft.fields.filter((f) => !standard.has(f.id))
    const listOf: FieldList = draft
    const ownBox = () => h('div', { class: 'ed-ssh' }, h('p', { class: 'hint' }, t('editor.ssh.ownHint')), h('div', { class: 'error ed-ssh-err', role: 'alert' }, sshErr),
      h('button', { class: 'link', type: 'button', onclick: () => sshUseOwn(false) }, row ? t('editor.ssh.keep') : t('editor.ssh.gen')))
    const sshNote = draft.type === 'ssh' && sshOwn ? [ownBox()]
      : draft.type === 'ssh' && row ? [h('div', { class: 'ed-ssh' }, h('button', { class: 'link', type: 'button', onclick: () => sshUseOwn(true) }, t('editor.ssh.replace')))]
      : draft.type === 'ssh' && !row ? [h('div', { class: 'ed-ssh' }, segmented<string>({ label: t('editor.ssh.choice'), value: 'gen', onChange: (v) => { if (v === 'own') sshUseOwn(true) }, options: [{ value: 'gen', label: t('editor.ssh.gen') }, { value: 'own', label: t('editor.ssh.own') }] })), ...(ssh === 'done'
      ? [h('div', { class: 'ed-ssh' }, callout({ tone: 'warn', icon: 'key', title: t('editor.ssh.title'), body: t('editor.ssh.body') }), h('button', { class: 'link', type: 'button', onclick: () => { for (const f of draft.fields) if (f.kind === 'ssh_private') f.value = ''; void sshOnOpen() } }, t('editor.ssh.regen')))] : [h('p', { class: 'sub ed-ssh', 'aria-live': 'polite' }, ssh === 'making' ? t('editor.ssh.making') : '')])] : []
    const layout = (all: Field[]): HTMLElement[] => {
      const by = (n: string) => all.find((f) => f.name === n), R = (f?: Field) => (f ? [fieldRow(f, listOf, listOf.fields.indexOf(f))] : [])
      const pair = (a?: Field, b?: Field) => (a && b ? [h('div', { class: 'ed-pair' }, ...R(a), ...R(b))] : [...R(a), ...R(b)])
      if (draft.type === 'card') return [...R(by('Cardholder')), ...R(by('Number')), ...pair(by('Expiry'), by('CVC')), ...R(by('PIN'))]
      if (draft.type === 'identity') return [...R(by('Full name')), ...R(by('Email')), ...pair(by('Phone'), by('Birth date')), ...R(by('Address')), ...R(by('Company'))]
      if (draft.type === 'ssh' && !row) return [...R(by('Host')), ...R(by('User')), ...R(by('Password')), ...sshNote, ...R(by('Public key')), ...R(by('Fingerprint')), ...all.filter((f) => f.kind === 'ssh_private').flatMap((f) => R(f))]
      return all.flatMap((f) => R(f))
    }
    const rows = (list: FieldList, only: Field[]) => only.map((f) => fieldRow(f, list, list.fields.indexOf(f)))
    // Websites as chips; Add opens an input chip, Enter or leaving it adds the site.
    const hostOf = (u: string) => { try { return new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(u) ? u : 'https://' + u).hostname || u } catch { return u } }
    const keepSite = (raw: string): boolean => {
      try { const v = normalizeUrl(raw), p = new URL(v); if (!p.hostname || /%|\s/.test(p.hostname)) throw new Error('bad'); draft.urls = draft.urls.filter(Boolean); draft.urls.push(v); urlErr = -1; adding = false; typedSite = ''; return true } catch { return false }
    }
    // Add attachment and removing one redraw the form: a good typed website goes into the draft, a bad one stays in the field.
    const holdTypedSite = () => {
      const raw = addIn.value.trim()
      if (!raw) return
      if (!keepSite(raw)) { typedSite = raw; adding = true }
    }
    const pendingSite = typedSite
    typedSite = ''
    if (pendingSite) adding = true
    const addIn = text(pendingSite, () => { if (urlErr >= 0) { urlErr = -1; siteErr.hidden = true } }, { placeholder: 'https://', 'aria-label': t('editor.website'), class: 'ed-site-in' })
    siteIn = addIn
    const siteErr = h('div', { class: 'error ed-err', role: 'alert', hidden: !(urlErr >= 0) }, urlMsg)
    const commitSite = (): boolean => {
      const raw = addIn.value.trim()
      if (!raw) { adding = false; return true }
      if (keepSite(raw)) { draw(); return true }
      urlErr = draft.urls.length; urlMsg = t('editor.err.url'); siteErr.textContent = urlMsg; siteErr.hidden = false; siteErr.scrollIntoView?.({ block: 'nearest' }); return false
    }
    addIn.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') { ev.preventDefault(); ev.stopPropagation(); commitSite() } else if (ev.key === 'Escape' && !addIn.value) { adding = false; draw() } })
    commitUrl = commitSite
    const siteList = draft.urls.filter(Boolean)
    const sitesIn = h('input', { type: 'text', hidden: true, tabindex: '-1', 'aria-hidden': 'true', autocomplete: 'off' }) as HTMLInputElement
    sitesIn.value = siteList.join('\n')
    const chips = h('div', { class: 'ed-chips' },
      ...siteList.map((u) => h('span', { class: 'ed-chip', 'data-url': u }, favTile({ title: hostOf(u) }, 20), h('span', { class: 'v' }, hostOf(u)),
        iconBtn('x', t('editor.website.remove'), () => { draft.urls = draft.urls.filter((x) => x && x !== u); draw() }))),
      adding ? h('span', { class: 'ed-chip ed-chip-in' }, addIn) : h('button', { class: 'ed-chip ed-add', type: 'button', onclick: () => { adding = true; focusId = 'site'; draw() } }, icon('plus', 14), 'Add'))
    addIn.dataset.fid = 'site'
    const sites = h('div', { class: 'ed-sec ed-sites' }, editField({ icon: 'globe', label: t('editor.website') + 's', input: sitesIn, onCopy: async () => { if (siteList.length) await copyText(pass, siteList.join('\n'), t('editor.website')) } }), siteErr)
    sites.querySelector('.col')!.append(chips)
    sites.querySelector('.col')!.querySelector('label')!.removeAttribute('for')
    const notes = h('textarea', { rows: '1', class: 'ed-notes', 'aria-label': t('editor.notes'), placeholder: t('editor.notes.ph'), autocomplete: 'off' })
    notes.value = draft.notes
    const grow = () => { notes.style.height = 'auto'; notes.style.height = notes.scrollHeight + 'px' }
    notes.addEventListener('input', () => { draft.notes = notes.value; if (draft.type !== 'note') grow() })
    if (draft.type !== 'note') queueMicrotask(grow)
    const noteBox = h('div', { class: 'ed-note' }, ef({ icon: 'note', label: t('editor.notes'), input: notes }).el, h('div', { class: 'ed-count mono' }, t('editor.note.count', { n: draft.notes.length })))
    notes.addEventListener('input', () => { (noteBox.lastElementChild as HTMLElement).textContent = t('editor.note.count', { n: draft.notes.length }) })
    if (draft.type === 'note') { notes.rows = 10; notes.placeholder = t('editor.note.ph') }
    const saveWord = () => draft.type === 'note' ? t('editor.done') : row ? SAVE_EDIT : t('editor.save')
    const save = h('button', { class: 'primary sm', type: 'submit', disabled: saving || sshBlocked() || undefined }, saving ? t('editor.saving') : saveWord())
    const label = TYPE_LABEL[draft.type]
    const main = MAIN_TYPES.includes(draft.type)
    const seg = segmented<string>({ label: t('editor.type.menu'), value: main ? draft.type : 'more', onChange: (v) => {
      if (v !== 'more') { swap(v as ItemType); return }
      const sync = () => seg.querySelectorAll('button').forEach((b, i) => b.setAttribute('aria-pressed', String(i === 5 ? !main : MAIN_TYPES[i] === draft.type)))
      menu(seg.lastElementChild as HTMLElement, [MORE_TYPES.map((k) => ({ label: TYPE_LABEL[k], run: () => swap(k) }))], t('editor.type.more'))
      sync()
    }, options: [...MAIN_TYPES.map((k) => ({ value: k as string, label: typeName(k) })), { value: 'more', label: main ? t('editor.type.more') : TYPE_LABEL[draft.type] }] })
    seg.classList.add('full', 'ed-seg')
    if (row) seg.querySelectorAll('button').forEach((b) => b.setAttribute('disabled', ''))
    const typeRow = row ? [] : [seg] // frame 51: an existing item has no type picker
    const sections = draft.sections!.map((s) => h('div', { class: 'ed-section' },
      confirm === 's:' + s.id
        ? h('div', { class: 'ed-field ed-confirm', role: 'alertdialog' }, h('div', { class: 't' }, t('editor.section.removeAsk', { name: s.name || '…' })),
            h('button', { class: 'danger', type: 'button', onclick: () => { draft.sections = draft.sections!.filter((x) => x !== s); confirm = ''; draw() } }, t('editor.field.removeOk')),
            h('button', { class: 'link', type: 'button', 'data-fid': 'keep', onclick: () => keepIt() }, t('editor.field.keep')))
        : h('div', { class: 'ed-line' }, text(s.name, (v) => { s.name = v }, { placeholder: t('editor.section.name'), 'aria-label': t('editor.section.name'), 'data-fid': 's:' + s.id }), iconBtn('trash', t('editor.section.remove'), () => askRemove('s:' + s.id))),
      ...rows(s, s.fields),
      h('button', { class: 'sm', type: 'button', onclick: () => addDialog(s) }, '+ ' + t('editor.field.add'))))
    const picker = h('input', { type: 'file', multiple: true, hidden: true }) as HTMLInputElement
    picker.addEventListener('change', () => { holdTypedSite(); pending.push(...(picker.files ?? [])); picker.value = ''; draw() })
    const attach = h('div', { class: 'ed-sec ed-att' }, h('div', { class: 't-label' }, t('attachments.title')),
      ...pending.map((f, n) => h('div', { class: 'ed-line' }, h('span', { class: 'v' }, `${f.name} · ${fmtSize(f.size)}`),
        iconBtn('trash', t('attachments.deleteFile', { name: f.name }), () => { holdTypedSite(); pending.splice(n, 1); draw() }))),
      h('button', { class: 'secondary sm add', type: 'button', onclick: () => picker.click() }, icon('paperclip', 14), t('attachments.add')), picker)
    const vaultRow = h('button', { class: 'ed-vault', type: 'button', disabled: !!row || (!!target && ctx.vaults.length < 2) || undefined, 'data-fid': 'vault', onclick: (ev: Event) => menu(ev.currentTarget as HTMLElement, [newVaults(ctx).map((v) => ({ label: v.name, icon: 'lock', run: () => { target = v; focusId = 'vault'; draw() } }))], t('editor.vault')) },
      icon('lock', 14), h('span', { class: 'k' }, t('editor.vault')), h('span', { class: 'v' }, target ? target.name : t('editor.vault.choose')), icon('chevron-right', 14))
    const banner = reusedN > 0 && !!pw0 && draft.fields.find((f) => canGenerate(f))?.value === pw0.value
      ? [h('div', { class: 'ed-banner', role: 'status' }, icon('hl-alert', 18), h('div', {}, reusedN === 1 ? 'This password is also used on 1 other site. ' : `This password is also used on ${reusedN} other sites. `,
          h('button', { class: 'link', type: 'button', onclick: () => void generateNew() }, 'Generate a new one')))] : []
    const form = h('form', { class: 'ed', novalidate: true }, ...banner, ...typeRow,
      (() => { const f = ef({ label: t('editor.title'), icon: typeGlyph(draft.type), input: text(draft.title, (v) => { draft.title = v; if (titleErr) { titleErr = ''; f.setError() } }, { placeholder: TITLE_PH[draft.type] ?? t('editor.title.ph'), 'data-fid': 'title', class: 'ed-title' }) }); if (titleErr) f.setError(titleErr); return f.el })(),
      ...(draft.type === 'ssh' && !row ? [] : sshNote), ...layout(stdFields),
      ...(draft.type === 'login' || draft.totp ? [ef({ label: t('editor.totp'), icon: 'qr', input: totpInput(), actions: [(() => { const b = iconBtn(shown.has('totp') ? 'eye-off' : 'eye', shown.has('totp') ? t('editor.hide') : t('editor.reveal'), () => { shown.has('totp') ? shown.delete('totp') : shown.add('totp'); draw() }); b.classList.remove('ib'); b.classList.add('cf-btn'); return b })()] }).el] : []),
      ...(draft.type === 'card' || draft.type === 'note' || (draft.type === 'ssh' && !row) ? [] : [sites]),
      draft.type === 'note' ? noteBox : ef({ label: t('editor.notes'), icon: 'note', input: notes }).el,
      h('div', { class: 'ed-sec' }, h('div', { class: 'ed-fh' }, t('editor.fields')),
        ...rows(listOf, custom),
        h('div', { class: 'ed-line' }, h('button', { class: 'sm', type: 'button', onclick: () => addDialog(listOf) }, icon('plus', 12), t('editor.field.add')), h('span', { class: 'hint' }, t('editor.fields.kinds'))),
        ...sections),
      attach,
      vaultRow,
      err,
      ...(row && !row.item.trashed ? [h('div', { class: 'ed-actions' },
        h('button', { class: 'danger-text', type: 'button', onclick: askDelete }, t('item.act.trash')))] : []))
    form.prepend(h('div', { class: 'ed-head' }, h('div', { class: 'ed-ht' }, favTile({ title: draft.title, type: draft.type }, 36), h('h1', {}, row ? t('editor.edit', { type: sentence(label) }) : t('editor.new', { type: sentence(label) }))),
      h('div', { class: 'ed-hbtns' }, h('button', { class: 'ghost sm', type: 'button', onclick: cancel }, t('editor.cancel')), save), refused))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      if (saving) return
      err.setAttribute('hidden', '')
      clearRefused()
      if (adding && !commitUrl()) return
      if (draft.type === 'card') { const e = draft.fields.find((f) => f.kind === 'month'); if (e?.value) draft.expires = e.value; else delete draft.expires }
      if (draft.type === 'passport' || draft.type === 'driver_licence') { const e = draft.fields.find((f) => f.name === 'Expires'); if (e?.value) draft.expires = e.value; else delete draft.expires }
      if (sshBlocked()) { showErr(sshErr || t('editor.ssh.badPublic')); return }
      const badF = draft.fields.find((f) => bad.has(f.id))
      if (badF) { showErr(t(badF.kind === 'month' ? 'editor.err.expiry' : 'editor.err.dob', { name: labelOf(badF) })); wrap.querySelector<HTMLElement>(`[data-fid="${CSS.escape(badF.id)}"]`)?.focus(); return }
      if (!draft.title.trim()) { titleErr = t('editor.err.title.field'); draw(); const ti = wrap.querySelector<HTMLElement>('[data-fid="title"]'); ti?.focus(); ti?.scrollIntoView?.({ block: 'center' }); return }
      for (const [n, u] of draft.urls.entries()) {
        let bad = false
        try { const v = normalizeUrl(u); if (v) { const p = new URL(v); if (!p.hostname || /%|\s/.test(p.hostname)) bad = true } } catch { bad = true }
        if (bad) { urlErr = n; urlMsg = t('editor.err.url'); draw(); const i = wrap.querySelector<HTMLElement>('.ed-sites'); i?.scrollIntoView?.({ block: 'center' }); return }
      }
      const into = target
      if (!into) { showErr(t('editor.err.vault')); vaultRow.focus(); vaultRow.scrollIntoView?.({ block: 'center' }); return }
      let item: Item
      try { item = prepareItem(draft) } catch (e) { showErr((e as Error).message); return }
      const made = draft.type === 'ssh' && !sshOwn && (!!row ? (row.item as Marked).keyOrigin === 'generated' : ssh === 'done')
      if (made) (item as Marked).keyOrigin = 'generated'; else delete (item as Marked).keyOrigin
      saving = true; save.setAttribute('disabled', ''); save.textContent = t('editor.saving')
      // The rest of the shell is inert until the save lands: a list click during the write would open the old
      // revision, and the select() below would then redraw it under the user and mask what they just revealed.
      const around = [...(wrap.closest('.app')?.querySelectorAll('.side, .topbar, .listcol') ?? [])]
      for (const el of around) el.setAttribute('inert', '')
      try {
        const id = row ? row.id : await pass.createItem(into.id, item)
        if (row) await pass.saveItem(into.id, row.id, item, row.revision, row.item)
        window.removeEventListener('beforeunload', onUnload)
        toast(t('editor.saved'))
        const failed = await uploadPending(id, into.id)
        await ctx.load(); ctx.select(id)
        if (failed.length) toast(failed.join(' '))
      } catch (e) {
        saving = false; save.removeAttribute('disabled'); save.textContent = row && draft.type !== 'note' ? SAVE_EDIT : draft.type === 'note' ? t('editor.done') : t('editor.save')
        if (refusedByPlan(e)) { refused.replaceChildren(...notSaved(ctx)); refused.removeAttribute('hidden'); refused.scrollIntoView?.({ block: 'nearest' }) }
        else showErr(ctx.fail(e))
      }
      finally { for (const el of around) el.removeAttribute('inert') }
    })
    wrap.replaceChildren(form, live)
    if (focusId) { const el = wrap.querySelector<HTMLElement>(`[data-fid="${CSS.escape(focusId)}"]`); focusId = ''; el?.focus() }
  }
  /** Uploads the picked files; returns one message per file that did not go (the item itself is already saved). */
  const uploadPending = async (id: string, vaultId: string): Promise<string[]> => {
    const failed: string[] = []
    for (const f of pending) {
      if (f.size > MAX_BYTES) { failed.push(t('attachments.tooBig', { name: f.name, max: MAX_BYTES / 1024 / 1024 })); continue }
      try { await pass.attachUpload(vaultId, id, f.name, f.type || 'application/octet-stream', new Uint8Array(await f.arrayBuffer())) } catch (e) { failed.push(t('attachments.failed', { name: f.name, why: ctx.fail(e) })) }
    }
    pending.length = 0
    return failed
  }
  /** The inline "Remove?" question: focus starts on "Keep it"; keeping puts it back on the row it was about. */
  const askRemove = (what: string) => { confirm = what; focusId = 'keep'; draw() }
  const keepIt = () => { focusId = confirm.startsWith('f:') ? 'h:' + confirm.slice(2) : confirm; confirm = ''; draw() }
  const okLeave = async () => !dirty() || await confirmDialog({ title: t('editor.leave.title'), body: t('editor.leave.body'), confirm: t('editor.leave.ok'), cancel: t('editor.leave.stay'), danger: true })
  ctx.canLeave = () => wrap.isConnected ? okLeave() : true
  const cancel = async () => { if (await okLeave()) leave() }
  wrap.addEventListener('keydown', (ev) => { if (ev.key === 'Escape' && !ev.defaultPrevented && !document.querySelector('.menu')) { ev.preventDefault(); ev.stopPropagation(); if (confirm) keepIt(); else void cancel() } })
  const askDelete = async () => { if (await confirmDialog({ title: t('item.trash.title', { title: row!.item.title }), body: t('editor.delete.body'), confirm: t('item.trash.ok'), cancel: t('editor.delete.keep'), danger: true })) await del() }
  const del = async () => {
    try {
      await pass.saveItem(home.id, row!.id, asTrashed(row!.item), row!.revision)
      toast(t('item.trash.done'))
      window.removeEventListener('beforeunload', onUnload)
      ctx.sel = undefined; await ctx.load(); ctx.go({ k: 'item' }); ctx.drawAll()
    } catch (e) {
      confirm = ''
      if (refusedByPlan(e)) { refused.replaceChildren(...notSaved(ctx)); refused.removeAttribute('hidden'); refused.scrollIntoView?.({ block: 'nearest' }) }
      else { draw(); showErr(ctx.fail(e)) }
    }
  }
  draw()
  queueMicrotask(() => wrap.querySelector<HTMLElement>('[data-fid="title"]')?.focus())
  void sshOnOpen()
  return wrap
}
