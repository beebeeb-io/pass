import type { PassApi, Vault } from '../pass.ts'
import { mayWrite, ownVault, planRefusalIn, type PlanInfo } from '../pass.ts'
import type { AppOptions, Ctx } from './ctx.ts'
import { h, icon } from './dom.ts'
import { t } from '../i18n.ts'
import { menu } from './ui.ts'

/** The plan as the client knows it. undefined: the call failed, change nothing. */
export async function planNow(pass: PassApi, ask = false): Promise<PlanInfo | null | undefined> {
  try { return await pass.plan(ask) } catch { return undefined }
}

/** The plan and the role: may this person write in this vault. */
export const writable = (ctx: Ctx, role: string = ctx.vault.role): boolean => mayWrite(ctx.plan) && !['viewer', 'reader', 'read'].includes(role)

/** The vault a new item or an import goes to: the open one when it is an own one or the person opened it, else the own one.
 *  undefined: only vaults of others are here and none was opened (travel mode can hide the own one), so the person chooses. */
export const newIn = (ctx: Ctx): Vault | undefined =>
  ctx.vault.role === 'owner' || ctx.picked === ctx.vault.id ? ctx.vault : ownVault(ctx.vaults)
/** The vaults something new can go to. */
export const newVaults = (ctx: Ctx): Vault[] => ctx.vaults.filter((v) => v.role !== 'viewer')

/** The server refused because the plan has ended. */
export const refusedByPlan = (e: unknown): boolean => !!planRefusalIn((e as unknown as Error)?.message ?? '')

/** Online, the plan has ended, and this browser has no copy it could open. */
export async function noCopyHere(pass: PassApi): Promise<boolean> {
  try {
    const p = await planNow(pass)
    return p?.state === 'offline' && !(await pass.hasCopy())
  } catch { return false }
}

export function openPlans(opts: AppOptions): void {
  window.open(opts.accountUrl + '/settings/billing?view=change', '_blank', 'noopener,noreferrer')
}

/** The day the plan stops syncing: "19 February", "19 February 2027" in another year. '' when there is none or it is over. */
export function endDay(iso: string | null): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  const now = new Date()
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate())
  const day = new Date(d.getFullYear(), d.getMonth(), d.getDate())
  if (day.getTime() <= today.getTime()) return ''
  return new Intl.DateTimeFormat('en-GB', d.getFullYear() === now.getFullYear()
    ? { day: 'numeric', month: 'long' } : { day: 'numeric', month: 'long', year: 'numeric' }).format(d)
}

/** The line under the top bar while the plan has ended. */
export function planBanner(ctx: Ctx, o: { onExport?: () => void; onAsk(): void }): HTMLElement | undefined {
  if (mayWrite(ctx.plan)) return undefined
  const offline = ctx.plan?.state === 'offline'
  const day = offline ? '' : endDay(ctx.plan?.syncEndsAt ?? null)
  const text = offline ? t('plan.off.body') : t('plan.ro.body') + (day ? ' ' + t('plan.ro.date', { date: day }) : '')
  const kids: Node[] = [icon(offline ? 'sh-offline' : 'info', 16), h('div', { class: 'plan-txt' }, h('b', {}, offline ? t('plan.off.title') : t('plan.ro.title')), h('span', {}, text)), h('button', { class: 'primary sm', type: 'button', onclick: () => openPlans(ctx.opts) }, t('plan.choose'))]
  if (offline) {
    if (o.onExport) kids.push(h('button', { class: 'sm', type: 'button', onclick: o.onExport }, t('plan.export')))
    kids.push(h('button', { class: 'ghost sm', type: 'button', 'aria-label': t('plan.more'), 'aria-haspopup': 'menu', title: t('plan.more'),
      onclick: (e: Event) => { menu(e.currentTarget as HTMLElement, [[{ label: t('plan.again'), icon: 'refresh', run: o.onAsk }]], t('plan.more')) } }, icon('more', 14)))
  }
  return h('div', { class: 'banner plan', role: 'status' }, ...kids)
}

/** The card of the editor after a save was refused: title, text and the link. */
export function notSaved(ctx: Ctx): Node[] {
  return [icon('info', 16), h('div', { class: 'plan-txt' }, h('b', {}, t('plan.refused.title')), h('span', {}, t('plan.refused.body'))), h('button', { class: 'link', type: 'button', onclick: () => openPlans(ctx.opts) }, t('plan.choose'))]
}
