// The in-page frame (extension/inpage.html): one card at a time, drawn at the field by content.ts. Runs in the extension's
// origin, so the page can read nothing in it and sees no key typed in it. It asks the worker for what to show; the worker
// takes the site from the sender's tab, never from anything the page says.
import { emit, send } from './kit.ts'
import type { Ctx } from './kit.ts'
import { suggestCard } from './suggest.ts'
import { otpCard } from './otp-card.ts'
import { dismissPrompt, promptCard } from './prompt.ts'
import type { FrameOpen, Reply } from '../messages.ts'

const PAD = 12 // .card margin: room for the shadow inside the iframe

async function init(): Promise<FrameOpen | undefined> {
  const token = location.hash.slice(1) // put there by content.ts; a frame a page made itself has none
  if (!token) return undefined
  for (let n = 0; n < 8; n++) {
    const r = await send<Reply>({ t: 'frameInit', token })
    if (r.ok && r.open) return r.open
    await new Promise((res) => setTimeout(res, 40))
  }
  return undefined
}

async function main() {
  const app = document.getElementById('app')!
  const open = await init()
  if (!open) return emit({ t: 'close' })
  let obs: ResizeObserver | undefined
  const ctx: Ctx = {
    open,
    mount(card) {
      obs?.disconnect()
      app.replaceChildren(card)
      obs = new ResizeObserver(() => emit({ t: 'size', h: Math.ceil(card.getBoundingClientRect().height) + 2 * PAD }))
      obs.observe(card)
    },
    redraw: () => void draw(),
  }
  const draw = async () => {
    if (open.card === 'otp') await otpCard(ctx)
    else if (open.card === 'save' || open.card === 'update') await promptCard(ctx)
    else await suggestCard(ctx) // 'suggest' and 'locked': the worker's state decides which one shows
  }
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !e.isTrusted) return
    if (open.card === 'save' || open.card === 'update') void dismissPrompt()
    else emit({ t: 'close', back: true })
  })
  await draw()
}
void main()
