// The "Beebeeb Pass" entry (WB-G01 to WB-G04b). The page holds it with the 12 words and the password taken out; both
// come back only for the account password, typed for this entry, every time (never the PIN). What is shown is dropped on Hide, on leaving the item, on lock and when the tab is hidden.
import { CONFIRM_MARK } from '../detect.ts'
import { t } from '../i18n.ts'
import { usageKey } from '../list.ts'
import { tooMany } from '../rate-limit.ts'
import type { Item, ItemRow, KeyEntrySecrets, PassApi } from '../pass.ts'
import { copyText } from './clipboard.ts'
import type { Ctx } from './ctx.ts'
import { h, icon } from './dom.ts'
import { fmtDate } from './format.ts'
import { callout, copyField, dialog, field } from './ui.ts'

export interface KeyTarget {
  vaultId: string
  itemId: string
  item: Item
  /** The vault is this person's own. */
  own: boolean
  onCopied?(): void
  /** Read-only rows only the own vault can give (one-time code, attachments). */
  extra?: HTMLElement[]
}

interface View {
  /** Drops everything secret from the page. An open confirm card stays, emptied. */
  conceal(): void
  /** The same, and closes the card. */
  hide(): void
}

const views = new Set<View>()
let watching = false
function watchTab() {
  if (watching || typeof document === 'undefined' || !document.addEventListener) return
  watching = true
  const conceal = () => { for (const v of views) v.conceal() }
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') conceal() })
  globalThis.addEventListener?.('pagehide', conceal)
}

export function hideKeyEntry(): void { for (const v of views) v.hide() }
/** The views are gone from the page (another item or panel, lock). */
export function disposeKeyEntry(): void { hideKeyEntry(); views.clear() }

// A shortcut for "password" elsewhere only opens the entry with the confirm card; nothing is copied.
let asked: { id: string; at: number } | undefined
export async function openKeyEntry(
  ctx: Pick<Ctx, 'pass' | 'vaults' | 'vault' | 'rows' | 'setVault' | 'select' | 'setFilter' | 'canLeave'>,
  itemId: string,
  vaultId?: string,
): Promise<void> {
  let target = vaultId ? ctx.vaults.find((v) => v.id === vaultId) : undefined
  // ctx.select only finds rows of the vault that is loaded: find the entry's vault when it is not this one.
  if (!target && !ctx.rows.some((r) => r.id === itemId) && ctx.vaults.length > 1) {
    for (const v of ctx.vaults) {
      if (v.id === ctx.vault.id) continue
      const rows = await ctx.pass.items(v.id).catch(() => [] as ItemRow[])
      if (rows.some((r) => r.id === itemId)) { target = v; break }
    }
  }
  if (target && target.id !== ctx.vault.id) {
    if (ctx.canLeave && !(await ctx.canLeave())) return
    await ctx.setVault(target)
  } else {
    ctx.setFilter?.({}) // clear the filter, as the palette does
  }
  if (!ctx.rows.some((r) => r.id === itemId)) return
  asked = { id: itemId, at: Date.now() }
  ctx.select(itemId)
}

/** The entry's tile: a person, in the list, the palette and the item head. */
export function keyTile(size?: number, cls = 'fav'): HTMLElement {
  const el = h('span', { class: cls, 'aria-hidden': 'true' }, icon('user', size ? Math.round(size * 0.5) : 16))
  if (size && el.style) { el.style.width = el.style.height = size + 'px'; el.style.borderRadius = Math.round(size * 0.26) + 'px' }
  return el
}

/** For a hidden field that asks for the EXISTING account password. "current-password" would let the browser fill it (no fresh
 *  confirmation), "new-password" makes it offer a generated one. Only while the text is hidden: on a readable field the same
 *  mark means a one-time code. The eye switches it to "off"; CONFIRM_MARK stays and keeps Beebeeb Pass itself away. */
export const CONFIRM_AUTOCOMPLETE = 'one-time-code'

/** The line that names what is stored on the entry but not on screen, or undefined. `elsewhere`: names the caller does not
 *  draw either. Never a value. */
export function alsoStored(item: Item, elsewhere: string[] = []): string | undefined {
  const names = (item.bb_withheld ?? []).filter((n) => n !== 'Earlier master key') // those have a row, however many there are
  // The two that have their own row. `bb_withheld` does not say whether a name is the entry's own field or one in a section:
  // the own one is taken off only when the blank fields of that name in the sections cannot account for all of them.
  for (const own of ['Master key', 'Password']) {
    if (!item.fields.some((f) => f.name === own)) continue
    const inSections = (item.sections ?? []).flatMap((s) => s.fields).filter((f) => f.name === own && !f.value).length
    if (names.filter((n) => n === own).length > inSections) names.splice(names.indexOf(own), 1)
  }
  const all = [...new Set([...names, ...elsewhere].map((n) => n.trim() || t('item.key.unnamed')))]
  return all.length ? t('item.key.alsoStored', { names: all.join(', ') }) : undefined
}

/** What an item can hold besides fields, by name, for a view that draws none of it. Never a value. */
export function storedExtras(item: Item): string[] {
  return [...(item.totp ? [t('item.code')] : []), ...(item.passkeys?.length ? [t('item.passkeys')] : []), ...(item.attachments ?? []).map((a) => a.name)]
}

type Mode = 'show' | 'copyWords' | 'copyPassword'

/** Whether the entry holds a value under `name`: the value itself is never here. */
export const holds = (item: Item, name: string) => item.bb_withheld ? item.bb_withheld.includes(name) : item.fields.some((f) => f.name === name)

const host = (url: string) => { try { return new URL(url).host || url } catch { return url } }

/** What the entry says about 12 words it keeps but this session can't open, or undefined when there are none. `own`: the vault is
 *  this person's. */
export function lockedLine(item: Item, own: boolean): string | undefined {
  if (!item.bb_locked) return undefined
  return t(holds(item, 'Master key') ? 'item.key.lockedOther' : own ? 'item.key.lockedOwn' : 'item.key.lockedOwner')
}

/** The entry's fields: hidden, and shown after the confirm card. */
export function keyEntryFields(pass: PassApi, target: KeyTarget): HTMLDivElement & { ask(): void; dispose(): void } {
  const { item } = target
  const hasWords = holds(item, 'Master key')
  const hasPassword = holds(item, 'Password')
  const hasEarlier = holds(item, 'Earlier master key')
  const locked = lockedLine(item, target.own)
  const root = h('div', { class: 'kg-fields' }) as HTMLDivElement & { ask(): void; dispose(): void }
  let secrets: KeyEntrySecrets | undefined
  let card: { clear(): void; close(): void } | undefined
  let epoch = 0

  const use = () => { void pass.recordUse(target.vaultId, target.itemId, usageKey(item), Date.now()) }
  const copySecret = async (text: string, label: string) => {
    await copyText(pass, text, label)
    use()
    target.onCopied?.()
  }

  const conceal = () => {
    epoch++
    card?.clear()
    if (!secrets) return
    secrets = undefined
    draw()
  }
  const view: View = { conceal, hide: () => { conceal(); card?.close() } }
  watchTab()
  views.add(view)
  root.dispose = () => { view.hide(); views.delete(view) }

  function openCard(mode: Mode) {
    if (card || (!hasWords && !hasPassword && !hasEarlier)) return
    const what = mode === 'copyWords' ? 'copy' : mode === 'copyPassword' ? 'copyPw' : !hasWords && !hasEarlier ? 'showPw' : hasPassword ? 'both' : 'show'
    const nothing = mode === 'show' ? 'item.key.notShown' : 'item.key.notCopied'
    let open = true
    let busy = false
    // Only when the browser refused the clipboard after the check: the next press copies it, without asking again.
    let held: string | undefined
    const input = h('input', { type: 'password', autocomplete: CONFIRM_AUTOCOMPLETE, [CONFIRM_MARK]: true }) as HTMLInputElement
    const eye = h('button', { class: 'act', type: 'button', 'aria-label': t('item.key.showTyped'), onclick: () => {
      const text = input.type === 'password'
      input.setAttribute('autocomplete', text ? 'off' : CONFIRM_AUTOCOMPLETE) // before the type: see CONFIRM_AUTOCOMPLETE
      input.type = text ? 'text' : 'password'
      eye.setAttribute('aria-label', t(text ? 'item.key.hideTyped' : 'item.key.showTyped'))
      eye.replaceChildren(icon(text ? 'eye-off' : 'eye'))
    } }, icon('eye'))
    const f = field({ label: t('item.password.label'), icon: 'lock', input, actions: [eye] })
    input.addEventListener('input', () => f.setError())
    // What was typed stays, selected, so typing again replaces it.
    const fail = (message: string) => { f.setError(message); input.focus(); if (input.value) input.select?.() }
    const label = () => t(mode === 'copyPassword' ? 'item.password' : 'item.key.words')
    const submit = async () => {
      if (busy) return
      if (held !== undefined) {
        try { await copySecret(held, label()) } catch { return fail(t('item.key.noClipboard')) }
        return d.close()
      }
      const password = input.value
      if (!password) return input.focus()
      if (!pass.revealKeyEntry) return fail(t('item.key.unavailable'))
      busy = true; ok.disabled = true; f.setError()
      const at = epoch
      void pass.touch()
      try {
        const got = await pass.revealKeyEntry(target.vaultId, target.itemId, password)
        if (!open) return // cancelled, locked or left: the answer is dropped
        if (at !== epoch) return fail(t(nothing))
        if (mode === 'show') { secrets = got; draw(); d.close(); return }
        const value = mode === 'copyWords' ? got.words : got.password ?? ''
        if (!value) return fail(t(nothing))
        try { await copySecret(value, label()) } catch {
          if (open && at === epoch) { held = value; input.value = ''; fail(t('item.key.noClipboard')) }
          return
        }
        d.close()
      } catch (e) {
        if (!open) return
        const message = e instanceof Error ? e.message : String(e)
        const limited = tooMany(message)
        fail(limited ? `${limited} ${t(nothing)}`
          : /wrong_password/.test(message) ? `${t('item.key.wrong')} ${t(nothing)}`
          : `${t('item.key.unchecked')} ${t(nothing)}`)
      } finally { busy = false; ok.disabled = false }
    }
    const cancel = h('button', { class: 'secondary', type: 'button', onclick: () => d.close() }, t('item.cancel'))
    const ok = h('button', { class: 'primary', type: 'button', onclick: () => void submit() }, t(`item.key.go.${what}`))
    input.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Enter') { e.preventDefault(); void submit() } })
    const d = dialog({ title: t('item.key.confirm'), focusFirst: input,
      body: [h('p', { class: 'kg-sub' }, t(`item.key.ask.${what}`)), f.el],
      actions: [cancel, ok],
      onClose: () => { open = false; held = undefined; input.value = ''; card = undefined } })
    d.el.classList.add('kg-scrim')
    // The shell's keys (Enter opens a row, arrows move) must not act under the card. Lock still does.
    d.el.addEventListener('keydown', (e) => {
      const k = e as KeyboardEvent
      if (!((k.metaKey || k.ctrlKey) && k.shiftKey && k.key.toLowerCase() === 'l')) k.stopPropagation()
    })
    // No close button (Cancel does it). Removed, not hidden: the dialog's focus trap would still count it.
    d.el.querySelector?.('.dlg-x')?.remove()
    card = {
      clear: () => {
        if (held !== undefined) f.setError(t('item.key.notCopied'))
        input.value = ''; held = undefined
      },
      close: () => d.close(),
    }
  }
  root.ask = () => openCard('show')

  /** A masked row: the eye opens the card, a copy confirms first and copies without showing. */
  const masked = (name: 'words' | 'password', iconName: string, label: string): HTMLElement => {
    const row = copyField({ icon: iconName, label, value: 'x'.repeat(14), secret: true,
      onCopy: async () => { openCard(name === 'words' ? 'copyWords' : 'copyPassword'); throw new Error('confirm first') } })
    row.querySelector('.cf-eye')?.addEventListener('click', (e) => { e.stopImmediatePropagation(); openCard('show') }, true)
    if (name === 'words') row.classList.add('noic')
    return row
  }
  const plain = (iconName: string | undefined, label: string, value: string, mono: boolean): HTMLElement => {
    const row = copyField({ icon: iconName ?? 'user', label, value, mono, onCopy: async () => { await copyText(pass, value, label, false); use() } })
    if (!iconName) row.classList.add('noic')
    return row
  }

  /** Hidden, the earlier words have no copy: Show, or a click on the row, opens the card, and copy is there once they are on screen. */
  const maskedEarlier = (): HTMLElement => {
    const label = t('item.key.earlier')
    const show = h('button', { class: 'cf-btn cf-eye', type: 'button', title: t('item.key.show'), 'aria-label': `${t('item.key.show')} ${label}`, onclick: () => openCard('show') }, icon('eye', 17))
    const row = h('div', { class: 'cf noic', 'data-secret': '1' }, h('div', { class: 'col' }, h('div', { class: 'lb' }, label), h('div', { class: 'vl dots' }, '\u2022'.repeat(14))), show)
    row.addEventListener('click', (e) => { if (!(e.target as HTMLElement).closest('button')) openCard('show') })
    return row
  }

  /** One set of 12 words with its buttons. */
  const wordsGrid = (words: string): HTMLElement[] => [
    h('ol', { class: 'kg-words' }, ...words.trim().split(/\s+/).map((w, i) => h('li', {}, h('span', { 'aria-hidden': 'true' }, String(i + 1)), h('em', {}, w)))),
    h('div', { class: 'kg-acts' },
      h('button', { class: 'sm', type: 'button', onclick: () => void copySecret(words, t('item.key.words')).catch(() => undefined) }, icon('copy', 14), t('item.key.copy')),
      h('button', { class: 'sm', type: 'button', onclick: conceal }, icon('eye-off', 14), t('item.hide')),
      h('span', { class: 'kg-leave' }, t('item.key.leave'))),
  ]
  const shownEarlier = (earlier: string[]): HTMLElement[] => earlier.length
    ? [h('div', { class: 'kg-label' }, t('item.key.earlier')), h('p', { class: 'kg-none' }, t('item.key.earlierNote')), ...earlier.flatMap(wordsGrid)]
    : []

  const shownWords = (words: string): HTMLElement[] => [
    h('div', { class: 'kg-label' }, t('item.key.masterKey')),
    ...(words
      ? [
          ...wordsGrid(words),
          callout({ tone: 'bad', icon: 'info', body: t('item.key.holds') }),
        ]
      : [h('p', { class: 'kg-none' }, t('item.key.noWords')),
          h('div', { class: 'kg-acts' }, h('button', { class: 'sm', type: 'button', onclick: conceal }, icon('eye-off', 14), t('item.hide')))]),
  ]

  const passwordRow = (): HTMLElement | undefined => {
    if (!hasPassword) return undefined
    const value = secrets?.password
    if (!value) {
      const hidden = masked('password', 'lock', t('item.password.label'))
      hidden.classList.add('noic')
      return hidden
    }
    const row = copyField({ icon: 'lock', label: t('item.password.label'), value, secret: true, onCopy: () => copySecret(value, t('item.password')) })
    row.classList.add('noic')
    const toggle = row.querySelector('.cf-eye') as HTMLElement | null
    toggle?.click() // shown; from here the eye hides everything again
    toggle?.addEventListener('click', (e) => { e.stopImmediatePropagation(); conceal() }, true)
    return row
  }

  // The rest of what the person put on the entry, read-only. Hidden values stay out here too.
  const readOnly = (iconName: string | undefined, label: string, value: string, sensitive = false): HTMLElement => {
    const row = copyField({ icon: iconName ?? 'user', label, value, onCopy: async () => { await copyText(pass, value, label, sensitive); use() } })
    if (!iconName) row.classList.add('noic')
    if (sensitive || value.includes('\n')) row.setAttribute('data-multi', '1')
    return row
  }
  const unseen = [...item.fields, ...(item.sections ?? []).flatMap((s) => s.fields)].filter((f) => (f.kind === 'pin' || f.kind === 'ssh_private' || (f.kind === 'otp' && !target.extra)) && f.value)
  // The item view draws the one-time codes (also a code in a field) and the files itself (`extra`); passkeys have no row on the entry anywhere.
  const extras = storedExtras({ ...item, totp: undefined, attachments: undefined })
  const also = alsoStored(item, [...unseen.map((f) => f.name), ...extras])
  const rest: HTMLElement[] = [
    ...(item.urls ?? []).map((u) => readOnly('globe', t('item.website'), u)),
    ...(item.sections ?? []).flatMap((s) => {
      const rows = s.fields.filter((f) => f.value && f.kind !== 'hidden' && f.kind !== 'pin' && f.kind !== 'ssh_private' && f.kind !== 'otp' && f.name !== 'Master key' && f.name !== 'Password')
      return rows.length ? [...(s.name ? [h('div', { class: 'kg-label' }, s.name)] : []), ...rows.map((f) => readOnly(undefined, f.name, f.value))] : []
    }),
    ...(item.notes ? [readOnly(undefined, t('item.notes'), item.notes, true)] : []),
    ...(target.extra ?? []),
    ...(also ? [h('p', { class: 'kg-none' }, also)] : []),
  ]

  function draw() {
    const kids: (HTMLElement | undefined)[] = []
    if (secrets && hasWords) kids.push(...shownWords(secrets.words))
    else if (hasWords) kids.push(masked('words', 'user', t('item.key.masterKey')))
    else if (!locked) kids.push(h('p', { class: 'kg-none' }, t('item.key.noWords')))
    if (locked) kids.push(h('p', { class: 'kg-none' }, locked))
    if (secrets) kids.push(...shownEarlier(secrets.earlier))
    else if (hasEarlier) kids.push(maskedEarlier())
    // The other fields in their stored order; no other hidden value is shown anywhere.
    let placed = false
    const place = () => { if (!placed) { placed = true; kids.push(passwordRow()) } }
    for (const f of item.fields) {
      if (f.name === 'Master key' || f.name === 'Created') continue
      if (f.name === 'Password') { place(); continue }
      if (f.kind === 'hidden' || f.kind === 'pin' || f.kind === 'ssh_private' || f.kind === 'otp' || !f.value) continue
      if (f.name === 'API base') kids.push(plain(undefined, t('item.key.server'), host(f.value), true))
      else if (f.kind === 'email') kids.push(plain('mail', f.name, f.value, false))
      else kids.push(plain(undefined, f.name, f.value, f.name === 'User ID'))
    }
    place()
    kids.push(...rest)
    const stored = item.fields.find((f) => f.name === 'Created')?.value
    const created = fmtDate(stored || item.created)
    if (created) kids.push(h('div', { class: 'cf kg-static' }, icon('calendar', 18),
      h('div', { class: 'col' }, h('div', { class: 'lb' }, t('item.createdLabel')), h('div', { class: 'vl mono' }, created))))
    if (!secrets && hasWords) kids.push(h('p', { class: 'enc' }, icon('shield', 13), t('item.key.holds')))
    root.replaceChildren(...kids.filter((x): x is HTMLElement => !!x))
  }
  draw()
  return root
}

/** The entry's own item view: no Edit, History, Send, Share, Move or Fill, and it can't be deleted. */
export function keyEntryPanel(ctx: Ctx, r: ItemRow, o: { slot: HTMLElement; extra?: HTMLElement[] }): HTMLElement {
  const it = r.item
  const fields = keyEntryFields(ctx.pass, { vaultId: ctx.vault.id, itemId: r.id, item: it, own: ctx.vault.role === 'owner', extra: o.extra })
  if (asked?.id === r.id) {
    const fresh = Date.now() - asked.at < 60_000
    asked = undefined
    if (fresh) queueMicrotask(() => { if (fields.isConnected) fields.ask() })
  }
  return h('article', { class: 'item kg' },
    h('div', { class: 'navrow' },
      h('button', { class: 'navback', type: 'button', onclick: () => (document.querySelector('.detail .backbtn') as HTMLElement | null)?.click() }, icon('chevron-right', 18), t('item.vault')),
      h('span', { class: 'navspace' })),
    h('div', { class: 'head' }, keyTile(48),
      h('div', { class: 'grow' }, h('h1', {}, it.title),
        h('div', { class: 'chips' }, h('span', { class: 'pill' }, t('item.key.type')), h('span', { class: 'pill' }, icon('lock', 12), ctx.vault.name),
          ...(it.trashed ? [h('span', { class: 'pill warn' }, t('item.trashed'))] : []))),
      h('div', { class: 'hact' })),
    fields,
    h('p', { class: 'sub' }, t('item.key.stays')),
    o.slot)
}
