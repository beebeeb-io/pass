// The login suggestions card: this site's logins (search, arrows, Enter), the password generator on a sign-up field, and
// the locked card when Pass is locked. A pick goes to the worker, which sends the login straight to the page's field.
import { el, emit, header, icon, itemButton, SEARCH_IC, send } from './kit.ts'
import { lockedCard } from './locked.ts'
import type { Ctx } from './kit.ts'
import type { MenuItem } from '../messages.ts'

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

export async function suggestCard(ctx: Ctx): Promise<void> {
  const card = el('div', 'card'); card.append(header())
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
      view.append(el('button', 'primary', 'Fill password', () => {
        emit({ t: 'fillPassword', password: pw })
      }), el('button', 'link', 'Generate another', () => void make()))
    }
    await make()
    card.append(foot()); return
  }

  const r = await send({ t: 'list' })
  if (!mine()) return
  if (r.never) return emit({ t: 'never' })
  if ((r as { off?: boolean }).off) return emit({ t: 'close' })
  if (!r.ok) { body.append(el('div', 'muted', 'Beebeeb Pass is unavailable.')); return }
  if (r.state && r.state !== 'unlocked') return ctx.mount(lockedCard(ctx, r.state, foot()))

  const hint = el('div', 'hint')
  const kbd = (k: string, w: string) => { const s = el('span'); s.append(el('kbd', '', k), w); return s }
  const setHint = (fill: boolean) => hint.replaceChildren(...(fill ? [kbd('↵', 'Fill')] : []), kbd('Esc', 'Close'))
  const fillFrom = async (it: MenuItem, at: number) => {
    const f = await send({ t: 'fill', vaultId: it.vaultId, id: it.id, at })
    if (!f.ok) return emit({ t: 'fillFailed', error: f.error })
    // The login went to the page's field through the worker; the code (if the login has one) goes to the clipboard.
    void send({ t: 'fillKind', kind: 'totp', vaultId: it.vaultId, id: it.id, copy: true })
  }
  const all = r.items ?? []
  if (!all.length) { body.append(empty('No logins for this site', 'Open Pass to pick another login.')); setHint(false) } else {
    const search = el('input', 'srch'); search.type = 'search'; search.placeholder = 'Search Pass'; search.setAttribute('aria-label', 'Search logins')
    const list = el('div')
    let shown = all, sel = 0
    const mark = () => [...list.querySelectorAll('button')].forEach((b, n) => b.classList.toggle('sel', n === sel))
    const stamp = (ev: Event) => performance.timeOrigin + ev.timeStamp
    const draw = () => {
      const q = search.value.trim().toLowerCase()
      shown = all.filter((it) => !q || `${it.title} ${it.sub}`.toLowerCase().includes(q))
      sel = 0
      list.replaceChildren(...(shown.length ? shown.map((it) => itemButton(it, (ev) => void fillFrom(it, stamp(ev)))) : [empty('No match', 'Nothing matches what you typed.')]))
      mark(); setHint(shown.length > 0)
    }
    search.addEventListener('input', draw)
    search.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') emit({ t: 'close', back: true })
      else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); if (shown.length) { sel = (sel + (e.key === 'ArrowDown' ? 1 : shown.length - 1)) % shown.length; mark() } }
      else if (e.key === 'Enter' && e.isTrusted && shown[sel]) void fillFrom(shown[sel], stamp(e))
    })
    body.append(search, el('div', 'lbl', 'Logins for this site'), list)
    draw()
    // The page field hands focus over (ArrowDown): the frame's window gets focus and the search box takes it.
    addEventListener('focus', () => search.focus())
  }
  card.append(hint, foot())
  // Painted with its rows: the content script times it from the pointer event.
  requestAnimationFrame(() => requestAnimationFrame(() => emit({ t: 'shown' }))) // after the iframe's size event (a resize observer runs after the frame it is drawn in)
}
