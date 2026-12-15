// The save / update prompts: a new login, a new password for a saved login, a site added to a saved login, a card to save.
import { el, emit, header, send } from './kit.ts'
import type { Ctx } from './kit.ts'
import type { Offer } from '../messages.ts'
import type { KindReply } from '../detect.ts'

const gone = () => emit({ t: 'close' })

/** Esc while a prompt is open: the same as "Not now". */
export const dismissPrompt = async (): Promise<void> => { await send({ t: 'dismiss' }); gone() }

function offerCard(o: Offer): HTMLElement {
  const card = el('div', 'card'); card.append(header())
  const who = o.username ? ` for ${o.username}` : ''
  if (o.kind === 'addurl') {
    card.append(el('div', 'body', `Add ${o.host} to “${o.title}”?`))
    const row = el('div', 'row')
    row.append(
      el('button', '', 'No', dismissPrompt),
      el('button', 'primary', 'Add', async () => {
        const r = await send({ t: 'save' })
        emit({ t: 'toast', msg: r.ok ? `Added ${o.host} to “${o.title}”` : r.error?.includes('changed on another') ? 'That item changed on another device. Not saved.' : 'Could not save' })
        gone()
      }))
    card.append(row)
    return card
  }
  card.classList.add('of')
  const user = o.username ?? ''
  const site = o.kind === 'new' ? o.host : o.title
  card.append(el('div', 'ttl', o.kind === 'new' ? 'Save login?' : 'Update password?'), el('div', 'cap', o.kind === 'new' ? 'New login' : 'Saved login'))
  const it = el('div', 'it'); const tx = el('span', 'tx'); tx.append(el('span', 't', site || o.host || ''))
  tx.append(el('span', 's', user ? user : o.host ?? '')); const pwm = el('span', 'pwm', '••••••••'); pwm.style.marginLeft = 'auto'
  it.append(el('span', 'tile', (((site || o.host) ?? '?')[0] ?? '?').toUpperCase()), tx, pwm); card.append(it)
  card.append(el('div', 'body', o.kind === 'new' ? `Save this login${who} to Beebeeb Pass?` : `Update the password${user ? ` for ${user}` : ''} in “${o.title}”?`))
  const row = el('div', 'row')
  row.append(
    el('button', '', 'Not now', dismissPrompt),
    el('button', 'primary', o.kind === 'new' ? 'Save' : 'Update', async () => {
      const r = await send({ t: 'save' }); emit({ t: 'toast', msg: r.ok ? 'Saved to Beebeeb Pass' : 'Could not save' }); gone()
    }))
  card.append(row)
  card.append(el('button', 'nv', 'Never for this site', async () => { await send({ t: 'never', on: true }); emit({ t: 'never' }) }))
  return card
}

function cardOfferCard(title: string): HTMLElement {
  const card = el('div', 'card'); card.append(header(), el('div', 'body', `Save “${title}” to Beebeeb Pass?`))
  const row = el('div', 'row')
  row.append(
    el('button', '', 'Not now', dismissPrompt),
    el('button', 'primary', 'Save', async () => { const r = await send<KindReply>({ t: 'saveCard' }); emit({ t: 'toast', msg: r.ok ? 'Saved to Beebeeb Pass' : 'Could not save' }); gone() }))
  card.append(row); return card
}

/** card 'save' | 'update': the worker holds what the page submitted; the frame asks for it (a card first, then a login) and draws it. */
export async function promptCard(ctx: Ctx): Promise<void> {
  const c = await send<KindReply>({ t: 'pendingCard' })
  if (c.offer) return ctx.mount(cardOfferCard(c.offer.title))
  const r = await send({ t: 'pending' })
  if (r.never) return emit({ t: 'never' })
  if (r.offer) return ctx.mount(offerCard(r.offer))
  gone()
}
