// The login suggestions card (frames 31, 31b): this site's logins first (arrows, Enter fills; one saved for another
// address of the site names it under the user name), a search over the whole vault typed
// here in the frame (the page sees no key), the password generator on a sign-up field, and the locked card when Pass is locked.
// A login saved for another site asks inline first: Fill, or Fill and remember this site. A pick goes to the worker, which sends the login straight to the page's field.
import { copyButton, el, emit, itemButton, SEARCH_IC, send } from './kit.ts'
import { bar, lockedCard, setRight } from './locked.ts'
import type { Ctx } from './kit.ts'
import type { MenuItem, Reply } from '../messages.ts'

type Row = MenuItem & { other?: boolean }
interface ListReply extends Reply { host?: string; pin?: boolean; desktop?: boolean; items?: Row[] }

const foot = (): HTMLElement => {
  const f = el('div', 'foot')
  f.append(el('button', '', 'Never offer on this site', async () => {
    await send({ t: 'never', on: true })
    emit({ t: 'never' })
    emit({ t: 'toast', msg: "Pass won't offer on this site. Change in Settings > Autofill." })
  }))
  return f
}

function empty(title: string, sub: string): HTMLElement {
  const e = el('div', 'empty'); const ic = el('span', 'ic'); ic.append(SEARCH_IC())
  e.append(ic, el('div', 'et', title), el('div', 'es', sub)); return e
}

const SEARCH_MS = 120

export async function suggestCard(ctx: Ctx): Promise<void> {
  const card = el('div', 'card'); card.append(bar())
  const body = el('div'); card.append(body)
  ctx.mount(card)
  const mine = () => card.isConnected

  if (ctx.open.role === 'new-password') {
    const view = el('div', 'gen'); body.append(view)
    const make = async () => {
      const r = await send({ t: 'generate' })
      if (!mine()) return
      if (!r.ok || !r.password) { emit({ t: 'close' }); return emit({ t: 'toast', msg: 'Could not generate a password' }) }
      const pw = r.password
      view.replaceChildren(el('div', 'cap', 'Generated password'), el('div', 'pw', pw))
      const m = el('div', 'meter'); for (let i = 0; i < 4; i++) m.append(el('i')); m.append(el('b', '', 'Strong')); view.append(m)
      if (r.unsaved) {
        view.append(el('div', 'say', "Pass can't save this now. Copy it first."))
        const a = el('div', 'ab two')
        a.append(copyButton(pw), el('button', '', 'Fill password', () => { emit({ t: 'fillPassword', password: pw, unsaved: true }) }))
        view.append(a, el('button', 'link', 'Generate another', () => void make()))
      } else {
        view.append(el('button', 'primary', 'Fill password', () => {
          emit({ t: 'fillPassword', password: pw })
        }), el('button', 'link', 'Generate another', () => void make()))
      }
    }
    await make()
    card.append(foot()); return
  }

  const r = await send<ListReply>({ t: 'list' })
  if (!mine()) return
  if (r.never) return emit({ t: 'never' })
  if ((r as { off?: boolean }).off) return emit({ t: 'close' })
  if (!r.ok) { body.append(el('div', 'muted', 'Beebeeb Pass is unavailable.')); return }
  if (r.state && r.state !== 'unlocked') return ctx.mount(lockedCard(ctx, r.state, undefined, { host: r.host, pin: r.pin, desktop: r.desktop }))
  const site = r.host ?? ''
  if (site) setRight(card, site)

  const hint = el('div', 'hint')
  const kbd = (k: string, w: string) => { const s = el('span'); s.append(el('kbd', '', k), w); return s }
  const setHint = (fill: boolean, back = false) => hint.replaceChildren(...(fill ? [kbd('↵', 'Fill')] : []), kbd('Esc', back ? 'Back' : 'Dismiss'))
  const fillFrom = async (it: Row, at: number, remember?: boolean) => {
    const other = it.other === true
    const f = await send({ t: other ? 'fillOther' : 'fill', vaultId: it.vaultId, id: it.id, at, ...(other ? { remember: !!remember } : {}) })
    if (!f.ok) return emit({ t: 'fillFailed', error: f.error })
    if (other && remember && (f as { remembered?: boolean }).remembered === false) emit({ t: 'toast', msg: 'Filled, but this site could not be added to the login.' })
    // The login went to the page's field through the worker; the code (if the login has one) goes to the clipboard.
    void send({ t: 'fillKind', kind: 'totp', vaultId: it.vaultId, id: it.id, copy: true })
  }
  const here = r.items ?? []
  const input = el('input', 'srch'); input.type = 'text'; input.placeholder = 'Search all logins…'; input.setAttribute('aria-label', 'Search all logins'); input.autocomplete = 'off'; input.spellcheck = false
  const badge = el('kbd', 'kb', '/'); const sw = el('div', 'sw'); sw.append(SEARCH_IC(), input, badge)
  const lbl = el('div', 'lbl', 'Suggested for this site')
  const list = el('div', 'list'); const ask = el('div')
  let shown: Row[] = here, sel = 0, asking: Row | undefined, found: Row[] | undefined, token = 0, timer = 0
  const mark = () => [...list.querySelectorAll('button')].forEach((b, n) => b.classList.toggle('sel', n === sel))
  const stamp = (ev: Event) => performance.timeOrigin + ev.timeStamp
  const closeAsk = () => { asking = undefined; ask.replaceChildren(); setHint(shown.length > 0) }
  const openAsk = (it: Row) => {
    asking = it
    const q = el('div', 'q'); q.append(el('b', '', `Saved for ${it.hosts || 'another site'}.`), ` Fill on ${site || 'this site'}?`)
    const a = el('div', 'ab')
    a.append(el('button', 'primary', 'Fill', (ev) => void fillFrom(it, stamp(ev))), ...(r.readOnly ? [] : [el('button', '', 'Fill and remember this site', (ev) => void fillFrom(it, stamp(ev), true))]))
    const p = el('div', 'ask'); p.append(q, a); ask.replaceChildren(p); setHint(true, true)
  }
  const pick = (it: Row, ev: Event) => { if (it.other) openAsk(it); else void fillFrom(it, stamp(ev)) }
  const draw = () => {
    const q = input.value.trim()
    shown = q ? (found ?? here.filter((it) => `${it.title} ${it.sub}`.toLowerCase().includes(q.toLowerCase()))) : here
    sel = 0; if (asking) closeAsk()
    lbl.hidden = !!q || !here.length
    list.replaceChildren(...(shown.length ? shown.map((it) => {
      const b = itemButton(it, (ev) => pick(it, ev))
      if (q && it.hosts) b.querySelector('.ret')?.before(el('span', 'host', it.hosts))
      else if (it.hosts) b.querySelector('.tx')?.append(el('span', 's', it.hosts))
      return b
    }) : []))
    if (!shown.length) list.append(q ? empty('No match', 'Nothing in your vault matches what you typed.') : empty('No logins for this site', 'Type to search every login.'))
    mark(); setHint(shown.length > 0); badge.textContent = q ? 'Esc' : '/'
  }
  input.addEventListener('input', () => {
    clearTimeout(timer); found = undefined; const q = input.value.trim(); const mark1 = ++token
    draw()
    if (!q) return
    timer = setTimeout(async () => {
      const s = await send<ListReply>({ t: 'searchAll', q })
      if (mark1 !== token || !card.isConnected) return
      if (s.ok && s.items) { found = s.items; draw() }
    }, SEARCH_MS) as unknown as number
  })
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      if (asking) { e.stopPropagation(); closeAsk(); return }
      emit({ t: 'close', back: true })
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); if (shown.length && !asking) { sel = (sel + (e.key === 'ArrowDown' ? 1 : shown.length - 1)) % shown.length; mark() } }
    else if (e.key === 'Enter' && e.isTrusted) {
      if (asking) void fillFrom(asking, stamp(e))
      else if (shown[sel]) pick(shown[sel], e)
    }
  })
  body.append(sw, lbl, list, ask)
  draw()
  // The page field hands focus over (ArrowDown): the frame's window gets focus and the search box takes it.
  addEventListener('focus', () => input.focus())
  card.append(hint)
  // Painted with its rows: the content script times it from the pointer event.
  requestAnimationFrame(() => requestAnimationFrame(() => emit({ t: 'shown' }))) // after the iframe's size event (a resize observer runs after the frame it is drawn in)
}
