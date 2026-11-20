// Send links (PM-23..23c): the list, the new-link form, the link-ready dialog, and the recipient's viewer for /s/<id>.
// Every key step runs in wasm through PassApi; the link key only ever lives in the URL fragment.
import type { Item, PassApi, SendInfo } from '../pass.ts'
import { t } from '../i18n.ts'
import { copyText } from './clipboard.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, ICONS, icon, lockup, toast } from './dom.ts'

Object.assign(ICONS, {
  send: '<path d="M20.5 3.5 10 14M20.5 3.5 14 20.5l-4-6.5-6.5-4Z"/>',
  shield: '<path d="M12 3.5 5 6v5.5c0 4.2 2.8 7.2 7 9 4.2-1.8 7-4.8 7-9V6Z"/>',
  check: '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
})

const HOUR = 3600
export const EXPIRES = [{ k: '1h', secs: HOUR }, { k: '1d', secs: 24 * HOUR }, { k: '7d', secs: 7 * 24 * HOUR }, { k: '30d', secs: 30 * 24 * HOUR }]
export const OPENS = [1, 5, 20, 0]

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
  const C = 2 * Math.PI * 11
  const svg = svgEl('svg', { class: 'sd-ring', viewBox: '0 0 28 28', 'aria-hidden': 'true' })
  svg.append(svgEl('circle', { class: 'track', cx: '14', cy: '14', r: '11' }),
    svgEl('circle', { class: 'arc', cx: '14', cy: '14', r: '11', 'stroke-dasharray': String(C), 'stroke-dashoffset': String(C * (1 - Math.min(1, Math.max(0, frac)))) }))
  return svg
}

const titles = new Map<string, string>() // links made in this tab: id -> item title (the server list has no titles)
let dismissed: string | undefined // the item whose form the user closed, so a redraw does not reopen it

export function sendPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const list = h('div', { class: 'sd-lists' }, h('p', { class: 'sd-muted' }, t('send.loading')))
  const root = h('section', { class: 'panel send', 'aria-label': t('send.title') },
    h('div', { class: 'sd-head' },
      h('div', {}, h('h1', {}, t('send.title')), h('p', { class: 'sd-muted' }, t('send.sub'))),
      h('button', { class: 'primary', type: 'button', onclick: () => { dismissed = undefined; openForm() } }, icon('plus', 15), t('send.new'))),
    list)
  let dlg: HTMLElement | undefined
  const close = () => { dlg?.remove(); dlg = undefined; document.removeEventListener('keydown', onKey) }
  const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { dismissed = ctx.sel; close() } }
  const show = (title: string, body: Node[], foot: Node[]) => {
    close()
    dlg = h('div', { class: 'sd-ov' }, h('div', { class: 'sd-dlg', role: 'dialog', 'aria-modal': 'true', 'aria-label': title },
      h('div', { class: 'sd-dh' }, h('h2', {}, title),
        h('button', { class: 'sd-x', type: 'button', 'aria-label': t('send.form.close'), onclick: () => { dismissed = ctx.sel; close() } }, icon('x', 16))),
      h('div', { class: 'sd-db' }, ...body), h('div', { class: 'sd-df' }, ...foot)))
    document.body.append(dlg)
    document.addEventListener('keydown', onKey)
    ;(dlg.querySelector('select, input, button.primary') as HTMLElement | null)?.focus()
  }

  async function draw() {
    let rows: SendInfo[]
    try { rows = await ctx.pass.sendList() } catch (e) { list.replaceChildren(h('p', { class: 'sd-err', role: 'alert' }, ctx.fail(e))); return }
    const now = Date.now()
    const act = rows.filter((r) => !isFinished(r, now)).sort((a, b) => a.expiresAt - b.expiresAt)
    const fin = rows.filter((r) => isFinished(r, now)).sort((a, b) => b.expiresAt - a.expiresAt)
    if (!rows.length) return void list.replaceChildren(h('p', { class: 'sd-muted' }, t('send.empty')))
    const name = (r: SendInfo) => r.itemTitle || titles.get(r.id) || t('send.untitled')
    const when = (ts: number) => new Date(ts).toISOString().slice(0, 10)
    const rowEl = (r: SendInfo, live: boolean) => {
      const left = r.maxViews > 0 ? r.maxViews - r.views : 0
      const sub = live
        ? [t('send.expiresIn', { when: whenText(r.expiresAt - now) }), r.maxViews > 0 ? t('send.viewsLeft', { left, max: r.maxViews }) : t('send.viewsUnlimited', { n: r.views }), ...(r.hasPassword ? [t('send.password')] : [])].join(' · ')
        : [r.views > 0 ? t('send.opened') : t('send.expired') + ' ' + when(r.expiresAt), r.views === 0 ? t('send.neverOpened') : ''].filter(Boolean).join(' · ')
      const badge = !live ? h('span', { class: 'sd-badge' }, r.views > 0 ? (r.expiresAt <= now ? t('send.expired') : t('send.opened')) : t('send.expired')) : undefined
      return h('li', { class: 'sd-row' }, h('span', { class: 'tile' }, icon('send', 16)),
        h('div', { class: 'sd-main' }, h('div', { class: 'sd-name' }, name(r)), h('div', { class: 'sd-sub' }, sub)),
        ...(live ? [ring(r.maxViews > 0 ? left / r.maxViews : (r.expiresAt - now) / (30 * 24 * HOUR * 1000)),
          h('button', { class: 'sd-revoke', type: 'button', onclick: () => void revoke(r) }, t('send.revoke'))] : [badge!]))
    }
    const group = (label: string, rs: SendInfo[], live: boolean) => rs.length ? [h('h3', { class: 'sd-gh' }, label), h('ul', { class: 'sd-group' }, ...rs.map((r) => rowEl(r, live)))] : []
    list.replaceChildren(...group(t('send.active'), act, true), ...group(t('send.finished'), fin, false), h('p', { class: 'sd-note' }, t('send.revokeHint')))
  }
  async function revoke(r: SendInfo) {
    if (!confirm(t('send.revokeConfirm'))) return
    try { await ctx.pass.sendRevoke(r.id); toast(t('send.revoked')); await draw() } catch (e) { toast(ctx.fail(e)) }
  }

  function openForm() {
    const items = ctx.rows.filter((r) => !r.item.trashed)
    if (!items.length) return show(t('send.form.title'), [h('p', {}, t('send.form.noItem'))], [h('button', { type: 'button', onclick: close }, t('send.form.close'))])
    const sel = h('select', { id: 'sd-item', 'aria-label': t('send.form.item') }, ...items.map((r) => h('option', { value: r.id, selected: r.id === ctx.sel }, r.item.title || t('send.untitled')))) as HTMLSelectElement
    let exp = EXPIRES[1]!, max = OPENS[0]!
    const seg = <T,>(label: string, opts: { v: T; text: string }[], cur: T, set: (v: T) => void) => {
      const bs = opts.map((o) => h('button', { type: 'button', class: 'sd-seg', 'aria-pressed': o.v === cur, onclick: () => { set(o.v); bs.forEach((b, i) => b.setAttribute('aria-pressed', String(opts[i]!.v === o.v))) } }, o.text))
      return h('div', { class: 'sd-line' }, h('span', { class: 'sd-lbl' }, label), h('div', { class: 'sd-segs', role: 'group', 'aria-label': label }, ...bs))
    }
    const pw = h('input', { type: 'password', class: 'sd-pw', autocomplete: 'new-password', 'aria-label': t('send.form.pwLabel'), hidden: true }) as HTMLInputElement
    const sw = h('input', { type: 'checkbox', role: 'switch', id: 'sd-sw', class: 'sd-sw', onchange: () => { pw.hidden = !sw.checked; if (sw.checked) pw.focus() } }) as HTMLInputElement
    const err = h('p', { class: 'sd-err', role: 'alert', hidden: true })
    const go = h('button', { class: 'primary', type: 'button', onclick: async () => {
      const row = items.find((r) => r.id === sel.value)
      if (!row) return
      if (sw.checked && !pw.value) { pw.focus(); return }
      go.disabled = true; go.textContent = t('send.form.creating'); err.hidden = true
      try {
        const r = await ctx.pass.sendCreate(ctx.vault.id, row.id, exp.secs, max, sw.checked ? pw.value : undefined)
        titles.set(r.id, row.item.title)
        dismissed = ctx.sel
        ready(r.url, exp.secs, max)
        void draw()
      } catch (e) { err.textContent = ctx.fail(e); err.hidden = false; go.disabled = false; go.textContent = t('send.form.create') }
    } }, t('send.form.create'))
    show(t('send.form.title'), [
      h('label', { class: 'sd-lbl', for: 'sd-item' }, t('send.form.item')), sel,
      seg(t('send.form.expires'), EXPIRES.map((e) => ({ v: e, text: t(`send.exp.${e.k}`) })), exp, (v) => { exp = v }),
      seg(t('send.form.opens'), OPENS.map((n) => ({ v: n, text: t(`send.max.${n}`) })), max, (v) => { max = v }),
      h('div', { class: 'sd-pwbox' }, icon('lock', 18),
        h('label', { for: 'sd-sw', class: 'sd-pwt' }, h('b', {}, t('send.form.pwTitle')), h('small', {}, t('send.form.pwSub'))), sw),
      pw,
      h('div', { class: 'sd-warn' }, icon('shield', 16), h('span', {}, t('send.form.keyNote'))), err,
    ], [go])
  }

  function ready(url: string, secs: number, max: number) {
    const span = whenText(secs * 1000)
    const opens = max === 1 ? t('send.ready.once') : max > 0 ? t('send.ready.times', { n: max }) : t('send.ready.unlimited')
    const copy = () => void copyText(ctx.pass, url, t('send.ready.copyLabel'))
    show(t('send.ready.title'), [
      h('div', { class: 'sd-ok', role: 'status' }, icon('check', 16), t('send.ready.created', { opens, span })),
      h('span', { class: 'sd-lbl' }, t('send.ready.link')),
      h('div', { class: 'sd-url' }, h('code', { 'data-testid': 'send-url' }, url),
        h('button', { class: 'sd-x', type: 'button', title: t('send.ready.copy'), 'aria-label': t('send.ready.copy'), onclick: copy }, icon('copy', 16))),
      h('div', { class: 'sd-warn' }, icon('shield', 16), h('span', {}, t('send.ready.warn'))),
      h('div', { class: 'sd-exp' }, h('b', {}, t('send.ready.expires', { when: span })),
        h('small', {}, max === 1 ? t('send.ready.left', { n: 1 }) : max > 0 ? t('send.ready.leftN', { n: max }) : '')),
    ], [h('button', { type: 'button', onclick: close }, t('send.ready.done')), h('button', { class: 'primary', type: 'button', onclick: copy }, icon('copy', 15), t('send.ready.copy'))])
  }

  void draw().then(() => { if (ctx.sel && dismissed !== ctx.sel && ctx.rows.some((r) => r.id === ctx.sel && !r.item.trashed) && root.isConnected) openForm() })
  return root
}

/** A 410 body may say "expired or used up": any hint of views running out wins; only a bare "expired" is expired. */
export const goneIsExpired = (m: string): boolean => /expired/i.test(m) && !/used|exhaust|views|opens|consumed/i.test(m)

type Opener = (id: string, key: string, password?: string) => Promise<Item>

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
    const expired = goneIsExpired(m)
    return state(expired ? t('send.view.expired') : t('send.view.usedUp'), expired ? t('send.view.expiredSub') : t('send.view.usedUpSub'))
  }

  const attempt = async (pw?: string): Promise<void> => {
    card(h('p', { class: 'sd-muted', role: 'status' }, t('send.view.opening')))
    try { return show(await open(id, key, pw)) } catch (e) {
      const m = msg(e)
      if (/410|used up|expired|gone/i.test(m)) return gone(m)
      if (/429|too many|locked/i.test(m)) return prompt(t('send.view.pwLocked'))
      if (/401|403|password/i.test(m)) return prompt(pw ? t('send.view.pwWrong') : undefined)
      if (/404|not found/i.test(m)) return gone('')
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
    const fs = item.fields.filter((f) => f.value).map((f) => field(f.name, f.value, f.kind === 'hidden'))
    for (const s of item.sections ?? []) for (const f of s.fields) if (f.value) fs.push(field(f.name, f.value, f.kind === 'hidden'))
    for (const u of item.urls) fs.push(field('URL', u, false))
    if (item.notes) fs.push(h('div', { class: 'sv-f' }, h('span', { class: 'sd-lbl' }, t('send.view.notes')), h('p', { class: 'sv-notes' }, item.notes)))
    card(h('div', { class: 'sv-head' }, h('h1', {}, item.title), h('span', { class: 'sd-badge' }, t('send.view.readonly'))),
      ...fs, h('p', { class: 'sd-muted' }, t('send.view.note')), get())
  }
  await attempt()
}
