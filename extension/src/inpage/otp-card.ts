// The one-time code card: this site's logins that hold a code; a click fills the code into the field.
import { el, emit, header, itemButton, send } from './kit.ts'
import { lockedCard } from './locked.ts'
import type { Ctx } from './kit.ts'
import type { KindItem, KindMsg, KindReply } from '../detect.ts'

const sendKind = (m: KindMsg) => send<KindReply>(m)

export async function otpCard(ctx: Ctx): Promise<void> {
  const card = el('div', 'card'); card.append(header())
  const body = el('div'); card.append(body); ctx.mount(card)
  const r = await sendKind({ t: 'listKind', kind: 'totp' })
  if (r.never) return emit({ t: 'never' })
  if (r.off) return emit({ t: 'close' })
  if (!r.ok) { body.append(el('div', 'muted', 'Beebeeb Pass is unavailable.')); return }
  if (r.state && r.state !== 'unlocked') return ctx.mount(lockedCard(ctx, r.state))
  if (!r.items?.length) { body.append(el('div', 'muted', 'No one-time code saved for this site.')); return }
  body.append(el('div', 'lbl', 'One-time codes for this site'))
  for (const it of r.items as KindItem[]) {
    body.append(itemButton(it, async () => {
      // The worker relays the code to the page's field; it does not come back here.
      const f = await sendKind({ t: 'fillKind', kind: 'totp', vaultId: it.vaultId, id: it.id })
      if (!f.ok) emit({ t: 'fillFailed', error: f.error })
    }))
  }
}
