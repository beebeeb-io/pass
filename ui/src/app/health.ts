// Password health (PM-25/25b): score, a list per category, an on-demand breach check. Classification and hashing run in
// core via PassApi; this file only draws and opens the editor.
import type { HealthReport, ItemRow, Vault } from '../pass.ts'
import { t } from '../i18n.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, ICONS, icon, tile } from './dom.ts'

Object.assign(ICONS, {
  'hl-alert': '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5v5M12 15.8v.2"/>',
  'hl-shield': '<path d="M12 3.5 5 6v5.5c0 4 3 7 7 8.5 4-1.5 7-4.5 7-8.5V6Z"/><path d="m9 12 2.2 2.2L15 10"/>',
  'hl-heart': '<path d="M12 19s-7-4.3-7-9.5A4 4 0 0 1 12 8a4 4 0 0 1 7 1.5C19 14.7 12 19 12 19Z"/>',
})

type View = NonNullable<Extract<Panel, { k: 'health' }>['view']>
type Entry = { vault: Vault; row: ItemRow }
interface Result { report: HealthReport; index: Map<string, Entry>; total: number }

const CATS: { view: View; key: keyof HealthReport; ic: string }[] = [
  { view: 'reused', key: 'reused', ic: 'hl-heart' },
  { view: 'weak', key: 'weak', ic: 'hl-alert' },
  { view: 'old', key: 'old', ic: 'clock' },
  { view: '2fa', key: 'missing2fa', ic: 'lock' },
  { view: 'http', key: 'http', ic: 'login' },
]
const flat = (r: HealthReport, k: keyof HealthReport): string[] => (k === 'reused' ? r.reused.flat() : (r[k] as string[]))

const results = new WeakMap<Ctx, Result>() // one check per unlock; going into a list and back does not re-run it

const hasPassword = (i: ItemRow['item']) => i.fields.some((f) => f.kind === 'hidden' && f.value)

/** Share of password logins that are not flagged anywhere. */
export function healthScore(r: HealthReport, total: number): number {
  if (total <= 0) return 100
  const bad = new Set<string>()
  for (const c of [...CATS.map((x) => x.key), 'breached'] as (keyof HealthReport)[]) flat(r, c).forEach((id) => bad.add(id))
  return Math.max(0, Math.round(100 * (1 - Math.min(bad.size, total) / total)))
}

async function run(ctx: Ctx): Promise<Result> {
  const index = new Map<string, Entry>()
  let total = 0
  for (const v of ctx.vaults) {
    const rows = v.id === ctx.vault.id ? (await ctx.load(), ctx.rows) : await ctx.pass.items(v.id)
    for (const row of rows) {
      if (row.item.trashed) continue
      index.set(row.id, { vault: v, row })
      if (hasPassword(row.item)) total++
    }
  }
  const report = await ctx.pass.healthReport(ctx.vaults.map((v) => v.id))
  const r = { report, index, total }
  results.set(ctx, r)
  return r
}

export function healthPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const view = panel?.k === 'health' ? panel.view : undefined
  const root = h('section', { class: 'panel hl', 'aria-label': t('health.title') })
  const draw = (res?: Result, busy?: boolean, err?: string) => root.replaceChildren(...(view && res ? list(ctx, res, view) : summary(ctx, res, busy, err, go)))
  const go = async () => {
    draw(undefined, true)
    try { draw(await run(ctx)) } catch (e) { draw(results.get(ctx), false, t('health.failed', { msg: ctx.fail(e) })) }
  }
  draw(results.get(ctx))
  return root
}

function summary(ctx: Ctx, res: Result | undefined, busy: boolean | undefined, err: string | undefined, go: () => void): HTMLElement[] {
  const out: HTMLElement[] = [h('h2', {}, t('health.title'))]
  if (err) out.push(h('div', { class: 'error', role: 'alert' }, err))
  if (busy) {
    out.push(h('p', { class: 'sub', role: 'status' }, t('health.syncing')),
      h('progress', { class: 'hl-bar', 'aria-label': t('health.progress') }))
  } else {
    if (!res) out.push(h('p', { class: 'sub' }, t('health.intro')))
    out.push(h('button', { class: 'primary', type: 'button', onclick: go }, res ? t('health.rerun') : t('health.run')))
  }
  if (res && !busy) {
    const score = healthScore(res.report, res.total)
    out.push(
      h('div', { class: 'hl-score', role: 'img', 'aria-label': `${t('health.score')}: ${score}%` },
        h('div', { class: 'hl-ring hl-s' + (score >= 80 ? 'good' : score >= 50 ? 'mid' : 'bad') },
          h('progress', { class: 'hl-ringbar', max: 100, value: score, 'aria-hidden': 'true' }), h('b', {}, `${score}%`)),
        h('p', { class: 'sub' }, res.total ? t('health.scoreOf', { n: score }) : t('health.empty'))))
    out.push(h('div', { class: 'hl-sec' }, t('health.toFix')),
      h('div', { class: 'group' }, ...[...CATS, { view: 'breached' as View, key: 'breached' as keyof HealthReport, ic: 'hl-shield' }].map((c) => {
        const n = c.key === 'breached' ? res.report.breached.length : flat(res.report, c.key).length
        return h('button', { class: 'row hl-cat', type: 'button', onclick: () => ctx.go({ k: 'health', view: c.view }) },
          h('span', { class: 'hl-ic' + (n ? ' bad' : '') }, icon(c.ic, 16)),
          h('span', { class: 'hl-name' }, t(`health.${c.view}.title`)),
          h('span', { class: 'cnt' }, String(n)))
      })))
  }
  out.push(h('div', { class: 'hl-sec' }, t('health.breachSection')), h('p', { class: 'sub hl-privacy' }, t('health.privacy')))
  return out
}

function list(ctx: Ctx, res: Result, view: View): HTMLElement[] {
  const cat = view === 'breached' ? 'breached' : CATS.find((c) => c.view === view)!.key
  const groups: string[][] = cat === 'reused' ? res.report.reused : [flat(res.report, cat)]
  const out: HTMLElement[] = [
    h('button', { class: 'link hl-back', type: 'button', onclick: () => ctx.go({ k: 'health' }) }, icon('back', 16), t('health.back')),
    h('h2', {}, t(`health.${view}.title`)),
    h('div', { class: 'hl-note' }, h('b', {}, t(`health.${view}.title`)), h('span', {}, t(`health.${view}.body`))),
  ]
  const shown = groups.map((g) => g.map((id) => res.index.get(id)).filter((e): e is Entry => !!e)).filter((g) => g.length)
  if (!shown.length) out.push(h('p', { class: 'sub' }, t('health.allGood')))
  shown.forEach((g, i) => {
    if (cat === 'reused') out.push(h('div', { class: 'hl-sec' }, t('health.group', { n: i + 1 })))
    out.push(h('div', { class: 'group' }, ...g.map((e) => h('div', { class: 'row hl-row' },
      tile(e.row.item),
      h('span', { class: 'hl-txt' }, h('span', { class: 'hl-title' }, e.row.item.title),
        h('span', { class: 'hl-meta' }, e.row.item.fields.find((f) => f.kind !== 'hidden' && /user|email/i.test(f.name) && f.value)?.value ?? e.vault.name)),
      h('button', { class: 'chip', type: 'button', 'aria-label': t('health.changeLabel', { title: e.row.item.title }),
        onclick: async () => { if (e.vault.id !== ctx.vault.id) await ctx.setVault(e.vault); ctx.go({ k: 'edit', row: e.row, type: e.row.item.type }) } }, t('health.change'))))))
  })
  return out
}
