import { TYPE_LABEL, typeWord } from '../../../ui/src/list.ts'
import { adoptDraft, asTrashed, blankItem, CONFLICT_MSG, newFieldId, normalizeUrl, prepareItem } from '../../../ui/src/edit.ts'
import { DEFAULT_GEN, isKeyEntry } from '../../../ui/src/pass.ts'
import { callout, confirmDialog, editField, favTile, menu } from '../../../ui/src/app/ui.ts'
import { fmtDay, parseDay, plainError } from '../../../ui/src/app/format.ts'
import { copyText } from '../../../ui/src/app/clipboard.ts'
import { t } from '../../../ui/src/i18n.ts'
import type { Field, Item, ItemRow, ItemType } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, icon, iconBtn, tile, show, toast, track, st, lockBtn, armClear, readOnly, canAdd } from './common.ts'
import { render, go } from './router.ts'
import { itemScreen } from './item.ts'
import { readPlan, openPlans } from './ended.ts'

export const TYPES: ItemType[] = ['login', 'card', 'identity', 'note']
export function newScreen(vaultId: string, back: () => void) {
  st.onEsc = back
  track('new', vaultId)
  show(h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Back'), lockBtn()),
    h('h1', {}, 'New item'), h('p', { class: 'sub' }, 'What do you want to store?'),
    h('div', { class: 'group' }, ...TYPES.map((ty) => h('button', { class: 'row', onclick: () => editScreen(vaultId, undefined, ty, back) },
      tile({ title: TYPE_LABEL[ty], type: ty }), h('span', { class: 'txt' }, h('span', { class: 't' }, TYPE_LABEL[ty]))))))
}

const SECRET_NAME = /^(number|cvc|cvv)$/i
const canGenerate = (f: Field) => f.kind === 'hidden' && /pass/i.test(f.name) && !/key/i.test(f.name)
const hostOf = (u: string) => { try { return new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(u) ? u : 'https://' + u).hostname || u } catch { return u } }

/** Edit or create an item: title, fields (a copy icon on every filled one), websites as chips, one-time secret, notes. Save pushes; a conflict keeps the draft on screen.
 *  `vaultId` '': a new item with no vault of one's own here and none picked; the form asks for one. */
export function editScreen(vaultId: string, row: ItemRow | undefined, type: ItemType, back: () => void) {
  if (readOnly(vaultId)) return row ? itemScreen(vaultId, row, back) : back()
  if (row && isKeyEntry(row.item)) return itemScreen(vaultId, row, back) // the entry is never edited
  st.onEsc = back
  const draft: Item = row ? structuredClone(row.item) : blankItem(type)
  const shown = new Set<string>()
  const added = new Set<string>() // fields made in this session: their name is editable and the X removes them
  let adding = false, reused = 0, siteErr = '', vaultName = st.vaults.find((v) => v.id === vaultId)?.name ?? ''
  let typedSite = '' // in the open website field, not added yet: every redraw puts it back
  const badDays = new Map<string, string>() // field id -> what was typed that is no day
  const err = h('div', { class: 'error', hidden: '' })
  const fail = (msg: string, retry = msg === CONFLICT_MSG) => {
    err.replaceChildren(msg, ...(retry ? [h('button', { class: 'link', type: 'button', onclick: () => void reload() }, 'Reload')] : []))
    err.removeAttribute('hidden')
    seeErr()
  }
  /** Something was refused: a vault that closed meanwhile shows its own screen, anything else a sentence under the form. */
  const refused = async (e: unknown) => {
    if ((await pass.state().catch(() => 'unlocked')) !== 'unlocked') return render()
    await readPlan()
    if (!canAdd()) return notSaved()
    fail(plainError(e))
  }
  // The line sits under the form, Save above it: bring it into view.
  const seeErr = () => err.scrollIntoView?.({ block: 'nearest' })
  // The plan ended: the form stays with what was typed (never sent anywhere), and says the save did not happen.
  const notSaved = () => {
    const plans = h('button', { class: 'link', type: 'button', onclick: () => openPlans(true) }, 'Choose a plan')
    plans.style.whiteSpace = 'nowrap'
    err.replaceChildren(h('b', {}, 'Not saved'), ' ', 'Your plan has ended. What you typed is still here: copy it, or choose a plan and save again.', ' ', plans)
    err.removeAttribute('hidden')
    seeErr()
  }
  // Reload after a refused save: the form stays, on the item as it is now, with everything typed still in it.
  // An item deleted or moved away keeps the message and the form: saving it as a new one would bring it back.
  const reload = async () => {
    const old = row
    if (!old) return void render()
    let clash = false
    try {
      const latest = (await pass.items(vaultId)).find((r) => r.id === old.id)
      if (!latest) return fail(t('editor.reload.gone'))
      if (latest.revision === old.revision) return fail(t('editor.reload.failed'), true)
      const r = await pass.rebaseItem(draft, old.item, latest.item)
      adoptDraft(draft, r.item); row = latest; clash = r.clash
    } catch (e) { return refused(e) }
    // Moved to Trash elsewhere: Save puts it back in the vault, it never writes the edit into Trash.
    const inTrash = !!row?.item.trashed
    if (inTrash) delete draft.trashed
    draw()
    if (inTrash) fail(t('editor.reload.trashed'))
    else if (clash) fail(t('editor.reload.clash')) // no Reload link: the latest version is taken over, Save works now
    else err.setAttribute('hidden', '')
  }
  const text = (value: string, on: (v: string) => void, attrs: Record<string, string> = {}) => {
    const i = h('input', { type: 'text', autocomplete: 'off', spellcheck: 'false', ...attrs })
    i.value = value
    i.addEventListener('input', () => on(i.value))
    return i
  }
  const area = (value: string, on: (v: string) => void, rows: number, label: string) => {
    const a = h('textarea', { rows: String(rows), 'aria-label': label, spellcheck: 'false', autocomplete: 'off' })
    a.value = value
    a.addEventListener('input', () => on(a.value))
    return a
  }
  /** editField with the copy icon first, then the extra buttons (frame 24: copy, new, eye). */
  const ef = (o: { icon: string; label: string; input: HTMLInputElement | HTMLTextAreaElement; actions?: HTMLElement[]; secret?: boolean; noIcon?: boolean }) => {
    const el = editField({ icon: o.icon, label: o.label, input: o.input, actions: o.actions,
      onCopy: async () => { const v = o.input.value; if (!v) return; await copyText(pass, v, o.label, !!o.secret); armClear(v, !!o.secret) } })
    const cb = el.querySelector('button.cf-btn[title="Copy"]')
    const first = el.querySelector('.cf-btn:not([title="Copy"]), .ib')
    if (cb && first && first !== cb) el.insertBefore(cb, first)
    if (o.noIcon) el.querySelector(':scope > .ic')?.remove()
    return el
  }
  const eye = (id: string, input: HTMLInputElement) => {
    const on = shown.has(id)
    return h('button', { class: 'cf-btn cf-eye', type: 'button', title: on ? 'Hide' : 'Reveal', 'aria-label': on ? 'Hide' : 'Reveal', 'aria-pressed': String(on),
      onclick: (e: Event) => { e.stopPropagation(); if (shown.has(id)) shown.delete(id); else shown.add(id); input.type = shown.has(id) ? 'text' : 'password'; draw() } }, icon(on ? 'eye-off' : 'eye', 17))
  }
  const btn = (name: string, label: string, on: () => void) => h('button', { class: 'cf-btn', type: 'button', title: label, 'aria-label': label, onclick: (e: Event) => { e.stopPropagation(); on() } }, icon(name, 17))
  const generate = async () => {
    const f = draft.fields.find(canGenerate); if (!f) return
    try { f.value = await pass.generate(DEFAULT_GEN); shown.add(f.id); reused = 0; draw() } catch (e) { fail(plainError(e)) }
  }

  const fieldEl = (f: Field): HTMLElement => {
    const card = draft.type === 'card'
    const name = f.name.trim().toLowerCase()
    const label = card ? ({ cardholder: 'Cardholder', number: 'Number', expiry: 'Expires', cvc: 'CVC', cvv: 'CVC', pin: 'PIN (optional)' } as Record<string, string>)[name] ?? f.name
      : /^birth ?date$/.test(name) ? 'Birthday' : draft.type === 'login' && /^user ?name$/.test(name) ? 'Email or username' : f.name || 'Field'
    const masked = f.kind === 'hidden' || f.kind === 'pin' || f.kind === 'otp' || (card && SECRET_NAME.test(name))
    const ic = card && name === 'number' ? 'card' : card && /^(cvc|cvv)$/.test(name) ? 'lock' : /^user ?name$/.test(name) ? 'user' : /password/.test(name) && f.kind === 'hidden' ? 'key'
      : f.kind === 'email' ? 'mail' : f.kind === 'phone' ? 'phone' : f.kind === 'date' || f.kind === 'month' ? 'calendar' : /address/.test(name) ? 'pin' : masked ? 'lock' : 'user'
    const set = (v: string) => { f.value = v }
    const attrs: Record<string, string> = { placeholder: f.kind === 'month' ? 'YYYY-MM' : '', 'aria-label': label, 'data-fid': f.id }
    let input: HTMLInputElement | HTMLTextAreaElement
    if (f.kind === 'multiline' || f.kind === 'ssh_private' || f.kind === 'ssh_public') input = area(f.value, set, 3, label)
    // Typed as it is shown everywhere (17 Aug 1990): the browser's own date field writes the order of its language.
    else if (f.kind === 'date') input = text(badDays.get(f.id) ?? (parseDay(f.value) ? fmtDay(f.value) : f.value), (v) => {
      const day = v.trim() ? parseDay(v) : ''
      if (day === undefined) badDays.set(f.id, v); else { badDays.delete(f.id); f.value = day }
    }, { ...attrs, placeholder: '17 Aug 1990' })
    else {
      const i = text(f.value, set, attrs)
      i.type = masked && !shown.has(f.id) ? 'password' : f.kind === 'email' ? 'email' : f.kind === 'phone' ? 'tel' : f.kind === 'month' ? 'month' : 'text'
      input = i
    }
    const actions: HTMLElement[] = []
    if (canGenerate(f)) actions.push(btn('gen', 'Generate a new password', () => void generate()))
    if (masked && input instanceof HTMLInputElement) actions.push(eye(f.id, input))
    else if (!masked) actions.push(btn('x', added.has(f.id) ? 'Remove field' : 'Clear', () => { if (added.has(f.id)) { draft.fields.splice(draft.fields.indexOf(f), 1); added.delete(f.id) } else f.value = ''; badDays.delete(f.id); draw() }))
    const main = ef({ icon: ic, label, input, actions, secret: masked })
    if (!added.has(f.id)) return main
    return h('div', { class: 'ed-added' }, ef({ icon: 'note', label: 'Field name', input: text(f.name, (v) => { f.name = v }, { placeholder: 'Name', 'aria-label': 'Field name' }) }), main)
  }

  const draw = () => {
    const card = draft.type === 'card'
    const fe = draft.fields.map((f) => ({ f, el: fieldEl(f) }))
    const exp = card ? fe.find((x) => x.f.kind === 'month') : undefined, cvc = card ? fe.find((x) => /^(cvc|cvv)$/i.test(x.f.name.trim())) : undefined
    const rows: HTMLElement[] = []
    for (const x of fe) {
      if (exp && cvc && x === exp) { const d = h('div', { class: 'cf-pair' }, exp.el, cvc.el); d.style.cssText = 'display:flex;gap:10px'; for (const e of [exp.el, cvc.el]) { e.style.flex = '1 1 0'; e.style.minWidth = '0' }; rows.push(d) }
      else if (exp && cvc && x === cvc) continue
      else rows.push(x.el)
    }
    const titleIn = text(draft.title, (v) => { draft.title = v }, { autofocus: '', 'aria-label': 'Title', placeholder: 'Title' })
    titleIn.classList.add('pe-title')
    const title = ef({ icon: 'note', label: 'Title', input: titleIn, actions: [favTile({ title: draft.title || '?', type: draft.type }, 40)], noIcon: true })
    const urls = draft.urls.filter(Boolean)
    const addIn = text(typedSite, (v) => { typedSite = v; siteErr = ''; sErr.hidden = true }, { placeholder: 'https://', 'aria-label': 'Website', class: 'ed-site-in' })
    const sErr = h('div', { class: 'error ed-err', role: 'alert' }, siteErr)
    sErr.hidden = !siteErr
    const checkUrl = (raw: string): string | undefined => {
      try { const v = normalizeUrl(raw), host = new URL(v).hostname; return host && !/%|\s/.test(host) ? v : undefined } catch { return undefined } // Chromium turns a space into %20 and takes it
    }
    const showSiteErr = () => { siteErr = 'Enter a website like example.com'; sErr.textContent = siteErr; sErr.hidden = false; sErr.scrollIntoView?.({ block: 'nearest' }) }
    const commit = () => {
      const raw = addIn.value.trim()
      if (!raw) { adding = false; typedSite = ''; return }
      const v = checkUrl(raw)
      if (!v) return showSiteErr()
      draft.urls = [...urls, v]; adding = false; typedSite = ''; siteErr = ''; draw()
    }
    addIn.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') { ev.preventDefault(); ev.stopPropagation(); commit() } else if (ev.key === 'Escape' && !addIn.value) { ev.stopPropagation(); adding = false; typedSite = ''; draw() } })
    const sitesIn = h('input', { type: 'text', hidden: '', tabindex: '-1', 'aria-hidden': 'true', autocomplete: 'off' })
    sitesIn.value = urls.join('\n')
    const chips = h('div', { class: 'ed-chips' },
      ...urls.map((u) => h('span', { class: 'ed-chip', 'data-url': u }, favTile({ title: hostOf(u) }, 20), h('span', { class: 'v' }, hostOf(u)),
        iconBtn('x', 'Remove website', () => { draft.urls = urls.filter((x) => x !== u); draw() }))),
      adding ? h('span', { class: 'ed-chip ed-chip-in' }, addIn) : h('button', { class: 'ed-chip ed-add', type: 'button', onclick: () => { adding = true; draw(); (document.querySelector?.('.ed-site-in') as HTMLElement | null)?.focus?.() } }, icon('plus', 14), 'Add'))
    const sites = h('div', { class: 'ed-sec ed-sites' }, editField({ icon: 'globe', label: 'Websites', input: sitesIn, onCopy: async () => { if (urls.length) await copyText(pass, urls.join('\n'), 'website', false); armClear('', false) } }), sErr)
    sites.querySelector('.col')?.append(chips)
    sites.querySelector('label')?.removeAttribute('for')
    const notesIn = area(draft.notes, (v) => { draft.notes = v }, draft.type === 'note' ? 10 : 3, draft.type === 'note' ? 'Note' : 'Notes')
    const notes = ef({ icon: 'note', label: draft.type === 'note' ? 'Note' : 'Notes', input: notesIn, secret: draft.type === 'note', noIcon: draft.type === 'note' })
    // A new item can still go to another vault; one that exists stays where it is (moving is in the vault tab).
    const into = row ? [] : st.vaults.filter((v) => v.role !== 'viewer')
    const inVault = [icon('lock', 18), h('span', { class: 'col' }, h('span', { class: 'lb' }, t('editor.vault')), h('span', { class: 'ed-vault-n' }, vaultId ? vaultName : t('editor.vault.choose')))]
    const vaultRow = into.length > 1 || (!row && !vaultId)
      ? h('button', { class: 'ef ed-vault', type: 'button', 'aria-haspopup': 'menu', onclick: (e: Event) => menu(e.currentTarget as HTMLElement, [into.map((v) => ({ label: v.name, icon: 'lock', run: () => { vaultId = v.id; vaultName = v.name; draw() } }))], t('editor.vault')) }, ...inVault, icon('chev', 14))
      : !row || draft.type === 'note' ? h('div', { class: 'ef ed-vault' }, ...inVault) : undefined
    const save = h('button', { class: 'primary', type: 'submit', form: 'ed-form' }, row ? 'Save changes' : 'Save')
    const form = h('form', { class: 'ed', id: 'ed-form' },
      ...(reused > 0 ? [callout({ tone: 'bad', icon: 'shield', body: h('span', {}, `This password is also used on ${reused} other site${reused === 1 ? '' : 's'}. `, h('button', { class: 'link', type: 'button', onclick: () => void generate() }, 'Generate a new one')) })] : []),
      title, ...rows,
      h('button', { class: 'chip', type: 'button', onclick: () => { const f: Field = { id: newFieldId(), name: '', kind: 'text', value: '' }; added.add(f.id); draft.fields.push(f); draw() } }, '+ Add field'),
      ...(draft.type === 'login' ? [ef({ icon: 'lock', label: 'Two-factor secret key', input: text(draft.totp ?? '', (v) => { draft.totp = v }, { placeholder: 'Base32 secret or otpauth:// link', type: shown.has('totp') ? 'text' : 'password', 'aria-label': 'Two-factor secret key' }), secret: true })] : []),
      ...(draft.type !== 'note' ? [sites] : []), notes, ...(vaultRow ? [vaultRow] : []), err,
      ...(row && !row.item.trashed ? [h('button', { class: 'danger-link', type: 'button', onclick: () => void trash() }, icon('trash', 14), t('item.act.trash'))] : []))
    // The two-factor secret has its own eye (the item's secret is not a field).
    const totpIn = form.querySelector('input[aria-label="Two-factor secret key"]') as HTMLInputElement | null
    if (totpIn) totpIn.closest('.ef')?.append(eye('totp', totpIn))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      // A website typed into the open field but not yet added is saved with the item; a bad one stays on screen and nothing is saved.
      // It also stays in its field until the save worked, so a refused one loses nothing.
      const typed = addIn.value.trim()
      const site = typed ? checkUrl(typed) : undefined
      if (typed && !site) return showSiteErr()
      if (draft.fields.some((f) => badDays.has(f.id))) return fail('Enter the date like 17 Aug 1990.')
      if (!vaultId) return fail(t('editor.err.vault'))
      save.setAttribute('disabled', '')
      try {
        const out = prepareItem(site ? { ...draft, urls: [...urls, site] } : draft)
        if (row) await pass.saveItem(vaultId, row.id, out, row.revision, row.item)
        else await pass.createItem(vaultId, out)
        await render()
        if (await Promise.resolve(pass.missedShares?.()).catch(() => false)) toast(t('shell.shares.behind'), 6000)
      } catch (e) {
        await refused(e)
        save.removeAttribute('disabled')
      }
    })
    show(h('div', { class: 'bar' }, iconBtn('x', 'Cancel', back), h('span', { class: 'ed-title' }, `${row ? 'Edit' : 'New'} ${typeWord(draft.type)}`), save),
      form)
  }
  // Health (frame 24): a password reused on other items shows its banner here, where it can be fixed.
  const pw0 = row?.item.fields.find((f) => f.kind === 'hidden' && /pass/i.test(f.name) && !/key/i.test(f.name))
  const openedId = row?.id
  if (openedId && pw0?.value) void Promise.resolve(pass.healthLocal?.([vaultId])).then((rep) => { const g = rep?.reused.find((x) => x.includes(openedId)); if (g && g.length > 1) { reused = g.length - 1; draw() } }).catch(() => undefined)
  if (vaultId && !vaultName) void Promise.resolve(pass.vaults()).then((vs) => { const n = vs.find((x) => x.id === vaultId)?.name; if (n) { vaultName = n; draw() } }).catch(() => undefined)
  /** To Trash, as in the vault tab: the item as it was read, never what was typed here. Only the Trash there deletes for good. */
  let trashing = false
  const trash = async () => {
    const at = row
    if (!at || at.item.trashed || trashing) return
    trashing = true
    try { await askTrash(at) } finally { trashing = false }
  }
  const askTrash = async (at: ItemRow) => {
    if (!(await confirmDialog({ title: t('item.trash.title', { title: at.item.title }), body: t('item.trash.body'), confirm: t('item.trash.ok'), cancel: 'Keep it', danger: true }))) return
    try { await pass.saveItem(vaultId, at.id, asTrashed(at.item), at.revision); await render(); toast(t('item.trash.done')) }
    catch (e) { await refused(e) }
  }
  draw()
}

export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  const back = () => void go({ ...v, screen: 'list', itemId: undefined })
  if (!st.vaults.length) st.vaults = await pass.vaults().catch(() => [])
  if (v.screen === 'new') return readOnly(v.vaultId ?? '') ? back() : newScreen(v.vaultId ?? '', back)
  const r = v.vaultId && v.itemId ? (await pass.items(v.vaultId)).find((x) => x.id === v.itemId) : undefined
  if (r && v.vaultId && !r.item.trashed) editScreen(v.vaultId, r, r.item.type, back); else back()
}
