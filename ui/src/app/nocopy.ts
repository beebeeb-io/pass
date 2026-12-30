// The account's plan has ended and this browser holds no copy: one page with Choose a plan, Export and Sign out.
import { t } from '../i18n.ts'
import type { Ctx } from './ctx.ts'
import { authShell } from './authshell.ts'
import { h, icon } from './dom.ts'
import { emergencyPanel } from './emergency.ts'
import { exportPanel } from './export.ts'
import { openPlans, planNow } from './plan.ts'
import { askSignOut, signingOut } from './signout.ts'
import { confirmOff, travelNow } from './travel.ts'

export function noCopyPage(ctx: Ctx): HTMLElement {
  const page = h('div', { class: 'nocopy' })
  let panel: (() => HTMLElement) | undefined // what is open in place of this page: Export, or Emergency access
  const draw = () => {
    if (panel) {
      page.replaceChildren(authShell([panel()], { back: { label: t('plan.none.back'), onClick: () => { panel = undefined; draw() } } }))
      return
    }
    const body = h('p', { class: 'sub' }, t('plan.none.body'))
    const acts = h('div', { class: 'nocopy-acts' },
      h('button', { class: 'primary wide', type: 'button', onclick: () => openPlans(ctx.opts) }, t('plan.choose')),
      h('button', { class: 'wide', type: 'button', onclick: () => { panel = () => exportPanel(ctx); draw() } }, t('plan.export')),
      h('button', { class: 'link', type: 'button', onclick: async () => {
        if (!(await askSignOut(ctx.pass, undefined, ctx.opts.typingElsewhere?.()))) return
        try { await signingOut(() => ctx.pass.signOut()) } catch { /* goes back to sign-in either way */ }
        await ctx.render()
      } }, t('account.security.signout')))
    page.replaceChildren(authShell([h('h1', {}, t('plan.none.title')), body, acts]))
    void travelNow(ctx.pass).then((on) => {
      if (!on || !body.isConnected || panel) return
      const row = h('div', { class: 'nocopy-travel' }, icon('sh-plane', 16), h('span', {}, t('plan.none.travel')),
        h('button', { class: 'link', type: 'button', onclick: () => { void confirmOff(ctx).then((off) => { if (off) row.remove() }) } }, t('plan.none.travelOff')))
      body.after(row)
    })
    // A contact who asked for access, or has it: saying no and taking it back work without a plan and without a copy.
    void (async () => {
      const g = (await ctx.pass.emergencyList()).find((x) => x.direction === 'grantor' && (x.state === 'requested' || x.state === 'released'))
      if (!g || !body.isConnected || panel) return
      body.after(h('div', { class: 'nocopy-travel' }, icon('clock', 16),
        h('span', {}, t(g.state === 'released' ? 'emergency.open.head' : 'emergency.asked', { email: g.email || t('emergency.unknownContact') })),
        h('button', { class: 'link', type: 'button', onclick: () => { panel = () => emergencyPanel(ctx); draw() } }, t('shell.emergencyReview'))))
    })().catch(() => undefined)
  }
  draw()
  const timer = setInterval(async () => {
    if (!page.isConnected) return clearInterval(timer)
    let s: string | undefined
    try { s = await ctx.pass.state() } catch { return }
    if (s !== 'unlocked') { clearInterval(timer); return void ctx.render() }
    const p = await planNow(ctx.pass)
    if (p !== undefined && p?.state !== 'offline') { clearInterval(timer); return void ctx.render() }
  }, 1000)
  const onVis = async () => {
    if (!page.isConnected) { document.removeEventListener('visibilitychange', onVis); return }
    if (document.visibilityState !== 'visible') return
    await planNow(ctx.pass, true)
    const p = await planNow(ctx.pass)
    if (p !== undefined && p?.state !== 'offline') { clearInterval(timer); document.removeEventListener('visibilitychange', onVis); return void ctx.render() }
  }
  document.addEventListener('visibilitychange', onVis)
  return page
}
