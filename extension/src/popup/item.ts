import { groupCode, usageKey, TYPE_LABEL, subtitle } from '../../../ui/src/list.ts'
import { plainError } from '../../../ui/src/app/format.ts'
import { pickBlock } from '../../../ui/src/app/pick.ts'
import { iconFor as siteIcon } from '../../../ui/src/app/icons.ts'
import { copyField, countdownRing, favTile } from '../../../ui/src/app/ui.ts'
import { copyText } from '../../../ui/src/app/clipboard.ts'
import { isKeyEntry } from '../../../ui/src/pass.ts'
import type { Field, Item, ItemRow } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, app, h, icon, iconBtn, show, toast, track, st, armClear, readOnly } from './common.ts'
import { editScreen } from './edit.ts'
import { popover, popItem } from './menu.ts'
import { siteOf } from './format.ts'
import { keyEntryScreen } from './key-entry.ts'
import { go } from './router.ts'
import { readPlan } from './ended.ts'

const SECRET_KINDS = new Set(['hidden', 'pin', 'ssh_private', 'otp'])
const MONO_KINDS = new Set(['hidden', 'pin', 'url', 'date', 'month', 'totp', 'ssh_private', 'ssh_public'])
const KIND_ICON: Record<string, string> = { email: 'mail', phone: 'phone', date: 'calendar', month: 'calendar', url: 'globe', hidden: 'lock', pin: 'lock', totp: 'clock', ssh_private: 'lock', ssh_public: 'key' }

/** A website becomes an open link only when it is http(s) (a bare host gets https). */
export function safeHref(raw: string): string | undefined {
  const s = raw.trim()
  if (!s || /[\s<>"]/.test(s)) return undefined
  try {
    const u = /^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? new URL(s) : /^[a-z][a-z0-9+.-]*:/i.test(s) && !/^[^/:]+:\d+(\/|$)/.test(s) ? undefined : new URL('https://' + s)
    return u && /^https?:$/.test(u.protocol) && u.hostname ? u.href : undefined
  } catch { return undefined }
}
const fmtExpiry = (v: string) => { const m = /^(\d{4})-(\d{2})/.exec(v.trim()); return m ? `${m[2]} / ${m[1]!.slice(2)}` : v }
const fmtDay = (v: string) => { const t = Date.parse(v); return Number.isFinite(t) && /^\d{4}-\d{2}-\d{2}/.test(v) ? new Date(t).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' }) : v }
const CARD_LABEL: Record<string, string> = { cardholder: 'Cardholder', number: 'Number', expiry: 'Expires', cvc: 'CVC', cvv: 'CVC', pin: 'PIN' }

/** Card number (frame 21): masked, but the last group stays readable. Re-applies after the eye toggles the shared paint. */
function keepLastGroup(el: HTMLElement, value: string) {
  const vl = el.querySelector('.vl') as HTMLElement | null
  const digits = value.replace(/\D/g, '')
  if (!vl || digits.length < 8) return
  const last = digits.slice(-(digits.length % 4 || 4))
  const groups = Math.ceil(digits.length / 4) - 1
  const masked = [...Array(groups).fill('\u2022\u2022\u2022\u2022'), last].join(' ')
  const apply = () => { if (vl.classList.contains('dots') && vl.textContent !== masked) vl.textContent = masked }
  new MutationObserver(apply).observe(vl, { attributes: true, childList: true, characterData: true, subtree: true })
  apply()
}

export function itemScreen(vaultId: string, r: ItemRow, back: () => void) {
  // The "Beebeeb Pass" entry has its own screen: no Edit, Send or Fill, and its secrets ask for the password.
  if (isKeyEntry(r.item)) return keyEntryScreen(vaultId, r, back)
  st.onEsc = back
  track('item', vaultId, r.id)
  let it: Item = r.item
  /** Every copy goes through the shared Clipboard: a secret clears after 30 s (the background keeps the timer once the popup closes), a username or website stays. */
  const copy = async (value: string, label: string, secret: boolean) => {
    await copyText(pass, value, label, secret)
    armClear(value, secret)
    void pass.recordUse(vaultId, r.id, usageKey(it), Date.now())
  }
  const sendLink = async () => {
    try {
      const l = await pass.sendCreate(vaultId, r.id, 86400, 1)
      await navigator.clipboard.writeText(l.url); await pass.touch(); toast('Send link copied (1 view, 24 h)')
    } catch (e) { toast(plainError(e)); if (await readPlan()) draw() }
  }
  const fill = async () => {
    try {
      const t = await pass.pickTarget?.()
      if (!t || !pass.fillPick) return toast('Could not fill')
      await pass.fillPick(vaultId, r.id, t.host)
      toast('Filled'); try { if (!location.hash) window.close() } catch { /* a test */ }
    } catch (e) { toast(plainError(e)) }
  }
  const draw = () => {
    const isCard = it.type === 'card'
    const cf = (o: { icon: string; label: string; value: string; copy?: string; secret?: boolean; mono?: boolean; multi?: boolean; actions?: HTMLElement[] }) => {
      const el = copyField({ icon: o.icon, label: o.label, value: o.value, secret: o.secret, mono: o.mono, actions: o.actions,
        onCopy: () => copy(o.copy ?? o.value, o.label, !!o.secret) })
      if (o.multi) { el.setAttribute('data-multi', '1'); const v = el.querySelector('.vl') as HTMLElement | null; if (v) { v.style.whiteSpace = 'pre-wrap'; v.style.overflow = 'visible' } }
      return el
    }
    const open = (href: string) => h('button', { class: 'cf-btn cf-open', type: 'button', title: 'Open ' + href, 'aria-label': 'Open ' + href, onclick: (e: Event) => { e.stopPropagation(); if (chrome.tabs?.create) void chrome.tabs.create({ url: href }); else window.open(href, '_blank', 'noopener,noreferrer') } }, icon('open', 17))
    const field = (f: Field) => {
      if (f.kind === 'otp') return code(f.value, f.name)
      const secret = SECRET_KINDS.has(f.kind) || (isCard && /^(number|cvc|cvv)$/i.test(f.name.trim()))
      const multi = f.kind === 'multiline' || f.kind === 'ssh_private' || f.kind === 'ssh_public'
      const name = f.name.trim().toLowerCase()
      const ic = isCard && name === 'number' ? 'card' : isCard && /^(cvc|cvv)$/.test(name) ? 'lock' : /^user ?name$/.test(name) ? (/^[^@\s]+@[^@\s]+$/.test(f.value) ? 'mail' : 'user')
        : /password/.test(name) && f.kind === 'hidden' ? 'key' : /address/.test(name) ? 'pin' : (Object.hasOwn(KIND_ICON, f.kind) ? KIND_ICON[f.kind]! : 'user')
      const shown = f.kind === 'month' && isCard ? fmtExpiry(f.value) : f.kind === 'date' ? fmtDay(f.value) : f.value
      const href = f.kind === 'url' ? safeHref(f.value) : undefined
      const el = cf({ icon: ic, label: isCard ? (CARD_LABEL[name] ?? f.name) : f.name, value: shown, copy: f.value, secret, mono: MONO_KINDS.has(f.kind) && !secret, multi, actions: href ? [open(href)] : [] })
      if (isCard && name === 'number' && secret) keepLastGroup(el, f.value)
      return el
    }
    const code = (secret: string, label = 'One-time code') => {
      const ring = h('span', { class: 'ringwrap', role: 'timer' })
      const el = copyField({ icon: 'lock', label, value: '', mono: true, actions: [ring],
        onCopy: async () => { const s = await pass.totp(secret); await copy(s.code, label, true) } })
      const vl = el.querySelector('.vl') as HTMLElement
      el.classList.add('totp')
      const tick = async () => {
        if (!el.isConnected && el.dataset.seen) return clearInterval(timer)
        el.dataset.seen = '1'
        try {
          const s = await pass.totp(secret)
          vl.textContent = groupCode(s.code)
          const rg = countdownRing(s.remaining, s.period)
          if (s.remaining <= 5) rg.classList.add('low')
          ring.setAttribute('aria-label', s.remaining + 's')
          ring.replaceChildren(rg as unknown as Node)
        } catch { vl.textContent = 'Invalid secret'; clearInterval(timer) }
      }
      const timer = setInterval(() => void tick(), 1000)
      void tick()
      return el
    }
    const website = (u: string) => { const href = safeHref(u); return cf({ icon: 'globe', label: 'Website', value: u, actions: href ? [open(href)] : [] }) }
    const pair = (...els: HTMLElement[]) => { const d = h('div', { class: 'cf-pair' }, ...els); d.style.cssText = 'display:flex;gap:10px'; els.forEach((e) => { e.style.flex = '1 1 0'; e.style.minWidth = '0' }); return d }
    const fields = [...it.fields, ...(it.sections ?? []).flatMap((s) => s.fields)].filter((f) => f.kind === 'otp' ? !!f.value.trim() : !!(f.value || f.name))
    const els = fields.map((f) => ({ f, el: field(f) }))
    const exp = isCard ? els.find((x) => x.f.kind === 'month') : undefined
    const cvc = isCard ? els.find((x) => /^(cvc|cvv)$/i.test(x.f.name.trim())) : undefined
    const rows: Node[] = []
    for (const x of els) {
      if (exp && cvc && x === exp) rows.push(pair(exp.el, cvc.el))
      else if (exp && cvc && x === cvc) continue
      else rows.push(x.el)
    }
    const d0 = it.urls[0] ? siteOf(/^[a-z][a-z0-9+.-]*:/i.test(it.urls[0]) ? it.urls[0] : 'https://' + it.urls[0]) : ''
    const canFill = it.type === 'login' && (it.urls.length > 0 || it.fields.some((f) => f.kind === 'hidden'))
    const scrolled = [document.scrollingElement, app.querySelector?.('.screen')].map((e) => (e as HTMLElement | null)?.scrollTop ?? 0)
    const more = h('button', { class: 'ib', type: 'button', title: 'More', 'aria-label': 'More', onclick: (e: Event) => {
      const p = popover(e.currentTarget as HTMLElement, 'more', 'More', popItem('send', 'Copy a one-time Send link', () => { p.close(); void sendLink() }))
    } }, icon('menu'))
    show(
      h('div', { class: 'bar' }, h('button', { class: 'ib back', type: 'button', title: 'Back', 'aria-label': 'Back', onclick: back }, icon('back'), h('span', { style: 'position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0)' }, 'Back')),
        ...(readOnly(vaultId) ? [] : [h('span', { class: 'bar-r' }, h('button', { class: 'edit', type: 'button', onclick: () => editScreen(vaultId, r, r.item.type, () => itemScreen(vaultId, r, back)) }, icon('edit', 14), 'Edit'), more)])),
      h('div', { class: 'head detail' }, favTile(it, 56, d0 ? siteIcon(d0) : undefined),
        h('div', {}, h('h1', {}, it.title), h('span', { class: 'sub' }, subtitle(it) || (TYPE_LABEL[it.type] ?? it.type)))),
      ...rows,
      ...(it.totp ? [code(it.totp)] : []),
      ...it.urls.map(website),
      ...(it.notes ? [cf({ icon: 'note', label: it.type === 'note' ? 'Note' : 'Notes', value: it.notes, secret: false, multi: true, copy: it.notes, actions: [] })] : []),
      pickBlock(pass, vaultId, r, toast),
      cf({ icon: 'calendar', label: 'Changed', value: new Date(it.updated).toLocaleString('en-GB', { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }) }),
      h('p', { class: 'note' }, icon('lock', 13), 'Encrypted on this device. Beebeeb can’t read this item.'),
      ...(canFill ? [h('button', { class: 'primary big fill-page', type: 'button', style: 'position:sticky;bottom:0;margin-top:auto;flex:none', onclick: () => void fill() }, icon('zap', 16), 'Fill on this page')] : []),
    )
    ;[document.scrollingElement, app.querySelector?.('.screen')].forEach((e, i) => { if (e && scrolled[i]) (e as HTMLElement).scrollTop = scrolled[i]! })
  }
  st.openDetail = { vaultId, id: r.id, back, refresh: (next) => { const same = next.revision === r.revision && JSON.stringify(next.item) === JSON.stringify(it); r = next; it = next.item; if (!same) draw() /* a copy records its use, which refreshes the open item: a redraw there wiped the "Copied" pill within a frame */ } }
  draw()
}

export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  if (!st.vaults.length) st.vaults = await pass.vaults().catch(() => [])
  const rows = v.vaultId ? await pass.items(v.vaultId) : []
  const r = rows.find((x) => x.id === v.itemId)
  const back = () => { track('list'); void go({ ...v, screen: 'list', itemId: undefined }) }
  if (r && v.vaultId && !r.item.trashed) itemScreen(v.vaultId, r, back); else back()
}
