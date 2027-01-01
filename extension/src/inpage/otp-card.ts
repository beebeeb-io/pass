// The one-time code card. Opened by a click in the code field (a list under the field) or, since 29, by itself when a code field
// appears (gesture 'none': the card at the top right with the code, its countdown ring and Fill). The code is fetched and drawn here,
// in the extension frame; Fill asks the worker, which relays the code to the page's field (it does not come back to the frame).
import { countdownRing } from '../../../ui/src/app/ui.ts'
import { AMBER, el, emit, header, itemButton, send } from './kit.ts'
import { lockedCard } from './locked.ts'
import type { Ctx } from './kit.ts'
import type { KindItem, KindMsg, KindReply } from '../detect.ts'

const sendKind = (m: KindMsg) => send<KindReply>(m)
/** A code the worker may hand over for display: code, period (s). Without it the code shows masked and Fill still works. */
type Shown = KindItem & { code?: string; period?: number }

const css = (e: HTMLElement, s: Record<string, string>) => { for (const [k, v] of Object.entries(s)) e.style.setProperty(k, v) }
const INK = 'oklch(.95 .006 85)', MUTE = 'oklch(.66 .01 78)', BG = 'oklch(.2 .012 72)'
const group = (c: string) => (c.length === 6 ? `${c.slice(0, 3)} ${c.slice(3)}` : c)

/** The 40 px ring, painted without a stylesheet (the frame sets its colours here). */
function ring(remaining: number, period: number): SVGElement {
  const s = countdownRing(remaining, period)
  const set = (sel: string, a: Record<string, string>) => { const n = s.querySelector(sel); if (n) for (const [k, v] of Object.entries(a)) n.setAttribute(k, v) }
  set('.tr', { fill: 'none', stroke: 'oklch(.32 .012 72)', 'stroke-width': '3' })
  set('.pr', { fill: 'none', stroke: AMBER, 'stroke-width': '3', 'stroke-linecap': 'round' })
  set('text', { fill: INK, 'font-size': '12', 'font-family': "'BB Mono',ui-monospace,monospace" })
  return s
}
const secondsLeft = (period: number) => period - ((Date.now() / 1000) % period)

async function autoCard(ctx: Ctx): Promise<void> {
  const r = await sendKind({ t: 'listKind', kind: 'totp' })
  // Nothing to offer (never-offer site, setting off, locked, signed out, no login with a code for this site): no card, no noise.
  if (!r.ok || r.never || r.off || (r.state && r.state !== 'unlocked') || !r.items?.length) return emit({ t: 'close' })
  const items = r.items as Shown[]
  const card = el('div', 'card'); css(card, { background: BG, color: INK, 'border-color': 'oklch(.3 .012 72)', 'border-radius': '16px' })
  const rows = items.map((it) => {
    const row = el('div'); css(row, { display: 'flex', 'align-items': 'center', gap: '12px', padding: '10px 12px' })
    const slot = el('span'); css(slot, { flex: 'none', width: '40px', height: '40px', display: 'block' })
    const tx = el('span'); css(tx, { display: 'flex', 'flex-direction': 'column', 'min-width': '0', flex: '1' })
    const lbl = el('span', '', `Code for ${it.title}`); css(lbl, { color: MUTE, 'font-size': '11px', 'line-height': '14px', overflow: 'hidden', 'text-overflow': 'ellipsis', 'white-space': 'nowrap' })
    const code = el('span'); css(code, { 'font-family': "'BB Mono',ui-monospace,monospace", 'font-size': '20px', 'line-height': '26px', 'letter-spacing': '.08em' })
    tx.append(lbl, code)
    const fill = el('button', '', 'Fill', async () => {
      const f = await sendKind({ t: 'fillKind', kind: 'totp', vaultId: it.vaultId, id: it.id })
      if (!f.ok) emit({ t: 'fillFailed', error: f.error })
    })
    css(fill, { width: 'auto', 'min-height': '28px', padding: '0 14px', 'border-radius': '999px', background: AMBER, color: 'oklch(.22 .01 70)', 'font-weight': '700', 'justify-content': 'center', flex: 'none' })
    const x = el('button', '', '\u00d7', () => emit({ t: 'close', back: true }))
    x.setAttribute('aria-label', 'Dismiss'); css(x, { width: '22px', 'min-height': '22px', padding: '0', 'justify-content': 'center', color: MUTE, 'font-size': '16px', flex: 'none', 'border-radius': '6px' })
    row.append(slot, tx, fill, x)
    const paint = () => {
      const p = it.period ?? 30
      slot.replaceChildren(ring(secondsLeft(p), p))
      code.textContent = it.code ? group(it.code) : '\u2022\u2022\u2022 \u2022\u2022\u2022'
    }
    paint()
    return { row, paint }
  })
  card.append(...rows.map((r) => r.row))
  ctx.mount(card)
  emit({ t: 'shown' })
  const tick = window.setInterval(async () => {
    if (!card.isConnected) return clearInterval(tick)
    for (const r of rows) r.paint()
    // A new code starts every period: ask for the fresh one when the old one ran out.
    if (items.some((i) => i.code && Math.floor(Date.now() / 1000) % (i.period ?? 30) === 0)) {
      const n = await sendKind({ t: 'listKind', kind: 'totp' })
      if (n.ok && n.items) (n.items as Shown[]).forEach((u) => { const o = items.find((i) => i.id === u.id && i.vaultId === u.vaultId); if (o) { o.code = u.code; o.period = u.period } })
    }
  }, 1000)
}

export async function otpCard(ctx: Ctx): Promise<void> {
  if (ctx.open.gesture === 'none') return autoCard(ctx)
  const card = el('div', 'card'); card.append(header())
  const body = el('div'); card.append(body); ctx.mount(card)
  const r = await sendKind({ t: 'listKind', kind: 'totp' })
  if (r.never) return emit({ t: 'never' })
  if (r.off) return emit({ t: 'close' })
  if (!r.ok) { body.append(el('div', 'muted', 'Beebeeb Pass is unavailable.')); return }
  if (r.state && r.state !== 'unlocked') { const li = r as unknown as { pin?: boolean; desktop?: boolean }; return ctx.mount(lockedCard(ctx, r.state, undefined, { pin: li.pin, desktop: li.desktop })) }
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
