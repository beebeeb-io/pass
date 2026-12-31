// Send links (PM-23..23c): the list, the new-link form, the link-ready dialog, and the recipient's viewer for /s/<id>.
// Every key step runs in wasm through PassApi; the link key only ever lives in the URL fragment.
import { mayWrite, type Item, type ItemRow, type PassApi, type SendInfo } from '../pass.ts'
import { t } from '../i18n.ts'
import { tooMany, tooManyUntil } from '../rate-limit.ts'
import { copyText } from './clipboard.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon, lockup, toast } from './dom.ts'
import { callout, confirmDialog, dialog, field, menu, pill, segmented, toggleSwitch } from './ui.ts'

const HOUR = 3600
export const EXPIRES = [{ k: '1h', secs: HOUR }, { k: '1d', secs: 24 * HOUR }, { k: '7d', secs: 7 * 24 * HOUR }]
export const OPENS = [1, 5, 20]

/** "23 h", "6 d", "12 min": the largest whole unit. */
export function whenText(ms: number): string {
  const m = Math.max(1, Math.round(ms / 60000))
  if (m < 60) return t('send.when.m', { n: m })
  const hh = Math.round(m / 60)
  if (hh < 48) return t('send.when.h', { n: hh })
  return t('send.when.d', { n: Math.round(hh / 24) })
}
export const isFinished = (s: SendInfo, now = Date.now()) => s.expiresAt <= now || (s.maxViews > 0 && s.views >= s.maxViews)

const svgEl = (name: string, attrs: Record<string, string>) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', name)
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v)
  return e
}
function ring(frac: number): SVGElement {
  const C = 2 * Math.PI * 9.5
  const svg = svgEl('svg', { class: 'sd-ring', viewBox: '0 0 24 24', 'aria-hidden': 'true' })
  svg.append(svgEl('circle', { class: 'track', cx: '12', cy: '12', r: '9.5' }),
    svgEl('circle', { class: 'arc', cx: '12', cy: '12', r: '9.5', 'stroke-dasharray': String(C), 'stroke-dashoffset': String(C * (1 - Math.min(1, Math.max(0, frac)))) }))
  return svg
}

// Link id -> where it came from, kept on this device so a reload can still title the row (ids only, no titles, no keys).
const KEY = 'send_items', REVOKED = 'send_revoked'
const store = (k: string): Record<string, unknown> => { try { return JSON.parse(localStorage.getItem(k) ?? '{}') as Record<string, unknown> } catch { return {} } }
const put = (k: string, v: Record<string, unknown>) => { try { localStorage.setItem(k, JSON.stringify(v)) } catch { /* private mode */ } }
let pending: string | undefined // set by the item's "Send link" action: the item whose form to open when the page shows
/** The item's "Send link" action calls this before `ctx.go({ k: 'send' })`; entering the page any other way opens no dialog. */
export const openSendFor = (itemId: string) => { pending = itemId }

/** Create a Send link and remember where it came from on this device (ids only). The key stays in the returned URL's fragment; the server never gets it. */
export async function createSendLink(ctx: Ctx, itemId: string, secs: number, max: number, password?: string) {
  const r = await ctx.pass.sendCreate(ctx.vault.id, itemId, secs, max, password || undefined)
  put(KEY, { ...store(KEY), [r.id]: { vaultId: ctx.vault.id, itemId } })
  return r
}
/** Revoke a Send link and mark it revoked in this device's list. */
export async function revokeSendLink(ctx: Ctx, id: string) {
  await ctx.pass.sendRevoke(id)
  put(REVOKED, { ...store(REVOKED), [id]: 1 })
}

export function sendPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const list = h('div', { class: 'sd-lists' }, h('p', { class: 'sd-muted' }, t('send.loading')))
  const root = h('section', { class: 'panel send', 'aria-label': t('send.title') },
    h('div', { class: 'sd-head' },
      h('div', {}, h('h1', {}, t('send.title')), h('p', { class: 'sd-muted' }, t('send.sub'))),
      ...(mayWrite(ctx.plan) ? [h('button', { class: 'primary sm', type: 'button', onclick: () => openForm() }, icon('plus', 14), t('send.new'))] : [])),
    list)
  let dlg: { close(): void } | undefined
  const show = (title: string, body: Node[], actions: HTMLButtonElement[], focusFirst?: HTMLElement) => {
    dlg?.close()
    dlg = dialog({ title, body, actions, focusFirst, onClose: () => { dlg = undefined } })
  }
  const close = () => dlg?.close()
  const titleOf = (id: string): string | undefined => {
    const src = store(KEY)[id] as { vaultId?: string; itemId?: string } | undefined
    return src?.itemId ? ctx.rows.find((r) => r.id === src.itemId)?.item.title || undefined : undefined
  }

  async function draw() {
    let rows: SendInfo[]
    try { rows = await ctx.pass.sendList() } catch (e) { list.replaceChildren(h('p', { class: 'sd-err', role: 'alert' }, ctx.fail(e))); return }
    const now = Date.now()
    const revoked = store(REVOKED)
    const act = rows.filter((r) => !isFinished(r, now)).sort((a, b) => a.expiresAt - b.expiresAt)
    const fin = rows.filter((r) => isFinished(r, now)).sort((a, b) => b.expiresAt - a.expiresAt)
    if (!rows.length) return void list.replaceChildren(h('p', { class: 'sd-muted' }, t(mayWrite(ctx.plan) ? 'send.empty' : 'send.emptyRead')))
    const name = (r: SendInfo) => r.itemTitle || titleOf(r.id) || t('send.untitled')
    const rowEl = (r: SendInfo, live: boolean) => {
      const left = r.maxViews > 0 ? r.maxViews - r.views : 0
      const sub = live
        ? [t('send.expiresIn', { when: whenText(r.expiresAt - now) }), r.maxViews > 0 ? t('send.viewsLeft', { left, max: r.maxViews }) : t('send.viewsUnlimited', { n: r.views }), ...(r.hasPassword ? [t('send.password')] : [])].join(' · ')
        : (r.views === 0 ? t('send.neverOpened') : t('send.viewsUnlimited', { n: r.views }))
      const status = revoked[r.id] ? t('send.revokedPill') : r.views > 0 ? t('send.opened') : t('send.expired')
      const more = h('button', { class: 'ghost sd-more', type: 'button', 'aria-label': t('send.more'), onclick: () => {
        menu(more, [[{ label: t('send.revoke'), icon: 'trash', danger: true, run: () => void revoke(r) }]], t('send.more'))
      } }, icon('more', 16))
      return h('li', { class: 'row sd-row' }, h('span', { class: 'tile' }, icon('send', 16)),
        h('div', { class: 'txt' }, h('div', { class: 't' }, name(r)), h('div', { class: 's' }, sub)),
        ...(live ? [ring(r.maxViews > 0 ? left / r.maxViews : (r.expiresAt - now) / (7 * 24 * HOUR * 1000)), more]
          : [pill(status, revoked[r.id] ? 'bad' : 'neutral')]))
    }
    const group = (label: string, rs: SendInfo[], live: boolean) => rs.length ? [h('div', { class: 't-label sd-gh' }, label), h('ul', { class: 'group sd-group' }, ...rs.map((r) => rowEl(r, live)))] : []
    list.replaceChildren(...group(t('send.active'), act, true), ...group(t('send.finished'), fin, false), h('p', { class: 'sd-note' }, t('send.revokeHint')))
  }
  async function revoke(r: SendInfo) {
    if (!await confirmDialog({ title: t('send.revokeTitle'), body: t('send.revokeConfirm'), confirm: t('send.revoke'), cancel: t('share.cancel'), danger: true })) return
    try { await revokeSendLink(ctx, r.id); toast(t('send.revoked')); await draw() } catch (e) { toast(ctx.fail(e)) }
  }

  function openForm(itemId?: string) {
    if (!mayWrite(ctx.plan)) return
    const items = ctx.rows.filter((r) => !r.item.trashed && !(r.item.type === 'account' || r.item.bb_account === true)) // never a link for the "Beebeeb Pass" entry
    if (!items.length) return show(t('send.form.title'), [h('p', {}, t('send.form.noItem'))], [h('button', { type: 'button', onclick: close }, t('send.form.close'))])
    let chosen = items.find((r) => r.id === (itemId ?? ctx.sel)) ?? items[0]!
    const nameOf = (r: ItemRow) => r.item.title || t('send.untitled')
    const sel = h('input', { id: 'sd-item', readonly: true, role: 'combobox', 'aria-haspopup': 'listbox', value: nameOf(chosen), onclick: () => choose(), onkeydown: (e: KeyboardEvent) => { if (e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowDown') { e.preventDefault(); choose() } } }) as HTMLInputElement
    const choose = () => menu(sel, [items.map((r) => ({ label: nameOf(r), icon: 'lock', run: () => { chosen = r; sel.value = nameOf(r) } }))], t('send.form.item'))
    const pick = field({ label: t('send.form.item'), icon: 'lock', input: sel, actions: [icon('chevron-down', 14) as unknown as HTMLElement] })
    pick.el.classList.add('sd-pick')
    let exp = EXPIRES[1]!, max = OPENS[0]!
    const seg = (label: string, opts: { v: string; text: string }[], cur: string, set: (v: string) => void) =>
      h('div', { class: 'field' }, h('span', { class: 't-label' }, label), segmented({ label, options: opts.map((o) => ({ value: o.v, label: o.text })), value: cur, onChange: set }))
    const pw = h('input', { type: 'password', class: 'sd-pw', autocomplete: 'new-password', 'aria-label': t('send.form.pwLabel'), hidden: true }) as HTMLInputElement
    const sw = toggleSwitch({ label: t('send.form.pwTitle'), checked: false, onChange: (v) => { pw.hidden = !v; if (v) pw.focus() } })
    const err = h('p', { class: 'sd-err', role: 'alert', hidden: true })
    const go = h('button', { class: 'primary sm', type: 'button', onclick: async () => {
      const row = chosen
      if (sw.checked && !pw.value) { pw.focus(); return }
      go.disabled = true; go.textContent = t('send.form.creating'); err.hidden = true
      try {
        const r = await createSendLink(ctx, row.id, exp.secs, max, sw.checked ? pw.value : undefined)
        ready(r.url, exp.secs, max)
        void draw()
      } catch (e) { err.textContent = ctx.fail(e); err.hidden = false; go.disabled = false; go.textContent = t('send.form.create') }
    } }, t('send.form.create'))
    show(t('send.form.title'), [
      pick.el,
      seg(t('send.form.expires'), EXPIRES.map((e) => ({ v: e.k, text: t(`send.exp.${e.k}`) })), exp.k, (v) => { exp = EXPIRES.find((e) => e.k === v)! }),
      seg(t('send.form.opens'), OPENS.map((n) => ({ v: String(n), text: t(`send.max.${n}`) })), String(max), (v) => { max = Number(v) }),
      h('div', { class: 'sd-pwbox' }, icon('lock', 16),
        h('div', { class: 'sd-pwt' }, h('b', {}, t('send.form.pwTitle')), h('small', {}, t('send.form.pwSub'))), sw),
      pw,
      callout({ tone: 'warn', icon: 'shield', body: t('send.form.keyNote') }), err,
    ], [go], go)
  }

  function ready(url: string, secs: number, max: number) {
    const span = whenText(secs * 1000)
    const spanFor = secs === 24 * HOUR ? t('send.ready.day') : span
    const opens = max === 1 ? t('send.ready.once') : t('send.ready.times', { n: max })
    const copy = () => void copyText(ctx.pass, url, t('send.ready.copyLabel'))
    const copyBtn = h('button', { class: 'primary sm', type: 'button', onclick: copy }, icon('copy', 14), t('send.ready.copy'))
    show(t('send.ready.title'), [
      pill(t('send.ready.created', { opens, span: spanFor }), 'ok', true),
      h('div', { class: 'sd-url' }, h('code', { 'data-testid': 'send-url', title: url }, url)),
      h('div', { class: 'sd-exp' }, ring(1), h('div', {}, h('b', {}, t('send.ready.expires', { when: span })),
        h('small', {}, max === 1 ? t('send.ready.left', { n: 1 }) : t('send.ready.leftN', { n: max })))),
    ], [copyBtn], copyBtn)
  }

  void draw().then(() => {
    const want = pending; pending = undefined
    if (want && root.isConnected && ctx.rows.some((r) => r.id === want && !r.item.trashed)) openForm(want)
  })
  return root
}

/** A 410 body may say "expired or used up": any hint of views running out wins; only a bare "expired" is expired. */
export const goneIsExpired = (m: string): boolean => /expired/i.test(m) && !/used|exhaust|views|opens|consumed/i.test(m)

/** The server's 410 body carries `reason`; the wasm error reads "http 410: {json}". Without it, fall back to guessing from the text. */
export type GoneReason = 'used_up' | 'expired' | 'revoked'
export function goneReason(m: string): GoneReason {
  const r = /"reason"\s*:\s*"(used_up|expired|revoked)"/.exec(m)?.[1] as GoneReason | undefined
  return r ?? (goneIsExpired(m) ? 'expired' : 'used_up')
}

type Opener = (id: string, key: string, password?: string) => Promise<Item>

const SECRET = new Set<string>(['hidden', 'pin', 'otp', 'ssh_private'])
/** `/s/<id>`: no sign-in. `open` is the host's `pass.sendOpen` (wasm free sendOpen); the key comes from the URL fragment. */
export async function sendViewer(root: HTMLElement, key: string, open?: Opener): Promise<void> {
  const id = /^\/s\/([^/]+)/.exec(location.pathname)?.[1] ?? ''
  history.replaceState(null, '', location.pathname) // the key leaves the address bar once read
  const card = (...kids: Node[]) => root.replaceChildren(h('main', { class: 'sv' }, h('div', { class: 'sv-top' }, lockup()), h('div', { class: 'sv-card' }, ...kids)))
  const get = () => h('a', { class: 'sv-get', href: 'https://beebeeb.io/pass', rel: 'noopener noreferrer' }, t('send.view.get'))
  const state = (title: string, sub: string) => card(h('h1', {}, title), h('p', { class: 'sd-muted' }, sub), get())
  if (!id || !key) return state(t('send.view.badKey'), t('send.view.badKeySub'))
  if (!open) return state(t('send.view.error'), t('send.view.errorSub'))
  const msg = (e: unknown) => (e instanceof Error ? e.message : String(e))
  // A 410 body may say "expired or used up": any hint of views running out wins; only a bare "expired" is expired.
  const gone = (m: string) => {
    const r = goneReason(m)
    const k = r === 'expired' ? 'expired' : r === 'revoked' ? 'revoked' : 'usedUp'
    return state(t(`send.view.${k}`), t(`send.view.${k}Sub`))
  }

  const attempt = async (pw?: string): Promise<void> => {
    card(h('p', { class: 'sd-muted', role: 'status' }, t('send.view.opening')))
    try { return show(await open(id, key, pw)) } catch (e) {
      const m = msg(e)
      if (/password_required/.test(m)) return prompt()
      if (/\b404\b|not found/i.test(m)) return state(t('send.view.unavailable'), t('send.view.unavailableSub'))
      if (/410|used up|expired|gone/i.test(m)) return gone(m)
      if (/429|too many|locked/i.test(m)) return prompt(tooMany(m) ?? tooManyUntil())
      if (/401|403|password/i.test(m)) return prompt(pw ? t('send.view.pwWrong') : undefined)
      return state(t('send.view.error'), t('send.view.errorSub'))
    }
  }
  const prompt = (error?: string) => {
    const input = h('input', { type: 'password', autocomplete: 'off', 'aria-label': t('send.view.pwLabel'), id: 'sv-pw' }) as HTMLInputElement
    const submit = () => { if (input.value) void attempt(input.value) }
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') submit() })
    card(h('h1', {}, t('send.view.pwTitle')), h('p', { class: 'sd-muted' }, t('send.view.pwSub')), input,
      ...(error ? [h('p', { class: 'sd-err', role: 'alert' }, error)] : []),
      h('button', { class: 'primary', type: 'button', onclick: submit }, t('send.view.pwOpen')), get())
    input.focus()
  }
  const show = (item: Item) => {
    const field = (label: string, value: string, secret: boolean) => {
      const v = h('span', { class: 'sv-v' + (secret ? ' masked' : '') }, secret ? '••••••••' : value)
      let shown = !secret
      const reveal = secret ? h('button', { class: 'sv-b', type: 'button', onclick: () => { shown = !shown; v.textContent = shown ? value : '••••••••'; reveal!.textContent = shown ? t('send.view.hide') : t('send.view.show') } }, t('send.view.show')) : undefined
      const copy = h('button', { class: 'sv-b', type: 'button', onclick: () => void navigator.clipboard.writeText(value).then(() => toast(t('send.view.copy'))) }, t('send.view.copy'))
      return h('div', { class: 'sv-f' }, h('span', { class: 'sd-lbl' }, label), h('div', { class: 'sv-row' }, v, ...(reveal ? [reveal] : []), copy))
    }
    const fs = item.fields.filter((f) => f.value).map((f) => field(f.name, f.value, SECRET.has(f.kind)))
    for (const s of item.sections ?? []) for (const f of s.fields) if (f.value) fs.push(field(f.name, f.value, SECRET.has(f.kind)))
    for (const u of item.urls) fs.push(field('URL', u, false))
    if (item.notes) fs.push(h('div', { class: 'sv-f' }, h('span', { class: 'sd-lbl' }, t('send.view.notes')), h('p', { class: 'sv-notes' }, item.notes)))
    card(h('div', { class: 'sv-head' }, h('h1', {}, item.title), h('span', { class: 'sd-badge' }, t('send.view.readonly'))),
      ...fs, h('p', { class: 'sd-muted' }, t('send.view.note')), get())
  }
  await attempt()
}
