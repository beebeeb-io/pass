// The locked / signed-out card: "Pass is locked", with Touch ID first when the desktop app is paired.
import { el, emit, header, LOCK_IC, send } from './kit.ts'
import type { Ctx } from './kit.ts'

/** Ask the paired desktop app to unlock (the system prompt). Resolves how it went; 'not_paired' means there is nothing to ask. */
async function tryUnlock(): Promise<'ok' | 'cancelled' | 'failed' | 'not_paired'> {
  const r = await send<{ ok: boolean; error?: string }>({ t: 'frameUnlock' })
  if (r.ok) return 'ok'
  return r.error === 'not_paired' ? 'not_paired' : r.error === 'cancelled' ? 'cancelled' : 'failed'
}

/** The card body for a locked or signed-out Pass. With autoUnlock set (a real click or focus in a login field, first time on this page) it asks the desktop app at once. */
export function lockedCard(ctx: Ctx, state: string, extra?: HTMLElement): HTMLElement {
  const card = el('div', 'card'); card.append(header())
  const locked = state === 'locked'
  const v = el('div', 'lock'); const ic = el('span', 'ic'); ic.append(LOCK_IC())
  const openPopup = () => { void send({ t: 'openPopup' }); emit({ t: 'close' }) }
  const unlock = async () => {
    const out = await tryUnlock()
    if (out === 'not_paired') return
    if (out !== 'ok') return emit({ t: 'unlockTried', outcome: out })
    emit({ t: 'unlockTried', outcome: 'ok' })
    ctx.redraw()
  }
  v.append(ic, el('div', 'et', locked ? 'Pass is locked' : 'Sign in to Pass'), el('div', 'es', locked ? 'Unlock to find a login.' : 'Sign in to find a login.'),
    el('button', 'primary', locked ? 'Unlock' : 'Sign in', async () => {
      if (!locked) return openPopup()
      const out = await tryUnlock()
      if (out === 'ok') { emit({ t: 'unlockTried', outcome: 'ok' }); ctx.redraw() } else if (out === 'not_paired') openPopup()
      else emit({ t: 'unlockTried', outcome: out })
    }))
  card.append(v)
  if (extra) card.append(extra)
  if (locked && ctx.open.autoUnlock) { ctx.open.autoUnlock = false; void unlock() }
  return card
}
