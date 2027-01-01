// The save / update prompts (frames 33, 34): a new login with the username shown, the password readable and the vault picked here; a new
// password with before and after and "Save as new", and the address it is saved for when that is another one of this site; a site added to a saved login; a card to save. The frame is an extension page, so it
// may hold the password the page submitted (the worker hands it over only on the frame's ask); the page sees none of it.
import { bar } from './locked.ts'
import { copyButton, el, emit, icon, plansButton, send } from './kit.ts'
import { PLAN_ENDED } from '../plan.ts'
import type { Ctx } from './kit.ts'
import type { Offer } from '../messages.ts'
import type { KindReply } from '../detect.ts'

const gone = () => emit({ t: 'close' })

/** Esc while a prompt is open: the same as "Not now". */
export const dismissPrompt = async (): Promise<void> => { await send({ t: 'dismiss' }); gone() }

interface Full extends Offer { password?: string; before?: string; asNew?: boolean; vaults?: { id: string; name: string; shared?: boolean }[] }

/** A password you can read: digits in blue, symbols in rose, monospace, so 1/l and 0/O cannot be confused. */
function readable(pw: string): HTMLElement {
  const p = el('div', 'pw')
  for (const ch of pw) p.append(el('span', /\d/.test(ch) ? 'd' : /[A-Za-z]/.test(ch) ? '' : 'y', ch))
  return p
}
const USER_IC = () => icon(16, [['circle', { cx: '12', cy: '8', r: '4' }], ['path', { d: 'M4 21a8 8 0 0 1 16 0' }]])
const KEY_IC = () => icon(16, [['circle', { cx: '8', cy: '15', r: '4' }], ['path', { d: 'm11 12 9-9m-3 3 3 3' }]])
const LAYERS_IC = () => icon(16, [['path', { d: 'm12 3 9 5-9 5-9-5z' }], ['path', { d: 'm3 13 9 5 9-5' }]])
const CHEV_IC = () => icon(14, [['path', { d: 'm6 9 6 6 6-6' }]])

function field(ic: SVGElement, label: string, value: Node | string, none = false): HTMLElement {
  const f = el('div', 'fld'); const tx = el('span', 'tx'); const v = typeof value === 'string' ? el('span', none ? 'v none' : 'v', value) : value
  tx.append(el('span', 'k', label), v); f.append(ic, tx); return f
}

function toastSaved(r: { ok: boolean; error?: string }, ok = 'Saved to Beebeeb Pass'): void {
  emit({ t: 'toast', msg: r.ok ? ok : r.error?.includes('changed on another') ? 'That item changed on another device. Not saved.' : 'Could not save' })
}

/** The plan ended: the card stays until it is closed. With a password: the page may hold the only other copy of it. */
function notSaved(ctx: Ctx, password = ''): void {
  emit({ t: 'hold' })
  const card = el('div', 'card of')
  card.append(bar(undefined, () => void dismissPrompt()), el('div', 'ttl', 'Not saved'),
    el('div', 'body', password ? 'Your plan has ended. Copy the password first.' : 'Your plan has ended.'))
  if (password) card.append(field(KEY_IC(), 'Password', readable(password)))
  const row = el('div', 'row')
  if (password) row.append(copyButton(password))
  row.append(plansButton())
  card.append(row)
  ctx.mount(card)
}

/** What every save button does with the answer: refused by the plan = notSaved; else the toast of today, and close. */
function after(ctx: Ctx, r: { ok: boolean; error?: string }, ok: string, password = ''): void {
  if (!r.ok && r.error === PLAN_ENDED) return notSaved(ctx, password)
  toastSaved(r, ok)
  gone()
}

function offerCard(ctx: Ctx, o: Full): HTMLElement {
  const card = el('div', 'card'); card.append(bar(undefined, () => void dismissPrompt()))
  if (o.kind === 'addurl') {
    card.append(el('div', 'body', `Add ${o.host} to “${o.title}”?`))
    const row = el('div', 'row')
    row.append(
      el('button', '', 'No', dismissPrompt),
      el('button', 'primary', 'Add', async () => {
        const r = await send({ t: 'save' })
        after(ctx, r, `Added ${o.host} to “${o.title}”`)
      }))
    card.append(row)
    return card
  }
  card.classList.add('of')
  const user = o.username ?? ''
  const pw = o.password ?? ''
  if (o.kind === 'new') {
    card.append(el('div', 'ttl', 'Save this login?'), field(USER_IC(), 'Username', user || 'No username', !user), field(KEY_IC(), 'Password', pw ? readable(pw) : el('span', 'v none', '••••••••')))
    const vaults = o.vaults ?? []
    const vp = el('label', vaults.length > 1 ? 'vp' : 'vp one'); const nm = el('span', 'nm', `Save to ${vaults[0]?.name ?? 'Beebeeb Pass'}`)
    const pick = el('select'); pick.setAttribute('aria-label', 'Vault')
    for (const v of vaults) pick.append(Object.assign(el('option', '', v.name), { value: v.id }))
    pick.addEventListener('change', () => { nm.textContent = `Save to ${pick.selectedOptions[0]?.textContent ?? ''}` })
    vp.append(LAYERS_IC(), nm); if (vaults.length > 1) vp.append(CHEV_IC(), pick)
    card.append(vp)
    const row = el('div', 'row')
    row.append(el('button', 'primary', 'Save', async () => { const r = await send({ t: 'save', ...(o.asNew ? { asNew: true } : {}), ...(vaults.length ? { vaultId: pick.value || vaults[0]!.id } : {}) }); after(ctx, r, 'Saved to Beebeeb Pass', pw) }), el('button', '', 'Not now', dismissPrompt))
    card.append(row)
    return card
  }
  card.append(el('div', 'ttl', user ? `Update password for ${user}?` : `Update password in “${o.title}”?`))
  if (o.savedFor) card.append(el('div', 'body', `Saved for ${o.savedFor}`))
  const ba = el('div', 'ba')
  for (const [k, v] of [['Before', o.before], ['After', pw]] as const) {
    if (!v) continue
    const d = el('div'); d.append(el('div', 'k', k), readable(v)); ba.append(d)
  }
  if (ba.childElementCount) card.append(ba)
  const row = el('div', 'row')
  row.append(
    el('button', 'primary', 'Update', async () => { const r = await send({ t: 'save' }); after(ctx, r, 'Saved to Beebeeb Pass', pw) }),
    el('button', '', 'Save as new', async () => {
      if (o.vaults?.[0]?.shared) return ctx.mount(offerCard(ctx, { ...o, kind: 'new', asNew: true })) // no own vault: the card names the one it goes into
      const r = await send({ t: 'save', asNew: true, ...(o.vaults?.[0] ? { vaultId: o.vaults[0].id } : {}) }); after(ctx, r, 'Saved to Beebeeb Pass', pw)
    }))
  card.append(row)
  return card
}

function cardOfferCard(ctx: Ctx, title: string): HTMLElement {
  const card = el('div', 'card'); card.append(bar(undefined, () => void dismissPrompt()), el('div', 'body', `Save “${title}” to Beebeeb Pass?`))
  const row = el('div', 'row')
  row.append(
    el('button', 'primary', 'Save', async () => { const r = await send<KindReply>({ t: 'saveCard' }); after(ctx, r, 'Saved to Beebeeb Pass') }),
    el('button', '', 'Not now', dismissPrompt))
  card.append(row); return card
}

/** card 'save' | 'update': the worker holds what the page submitted; the frame asks for it (a card first, then a login) and draws it. */
export async function promptCard(ctx: Ctx): Promise<void> {
  const c = await send<KindReply>({ t: 'pendingCard' })
  if (c.offer) return ctx.mount(cardOfferCard(ctx, c.offer.title))
  const r = await send({ t: 'pending', full: true })
  if (r.never) return emit({ t: 'never' })
  if (r.offer) {
    if (r.offer.kind === 'refused') return notSaved(ctx, (r.offer as Full).password)
    return ctx.mount(offerCard(ctx, r.offer))
  }
  gone()
}
