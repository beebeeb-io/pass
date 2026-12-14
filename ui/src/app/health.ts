// Password health (PM-25/25b): score, a list per category, an on-demand breach check. Classification and hashing run in
// core via PassApi; this file only draws and opens the editor.
import type { HealthReport, ItemRow, Vault } from '../pass.ts'
import { t } from '../i18n.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon, tile } from './dom.ts'
import { fmtDate } from './format.ts'
import { callout, toggleSwitch } from './ui.ts'

type View = NonNullable<Extract<Panel, { k: 'health' }>['view']>
type Entry = { vault: Vault; row: ItemRow }
interface Result { report: HealthReport; index: Map<string, Entry>; total: number; inspected: Set<string>; at: number }

const CATS: { view: View; key: keyof HealthReport; ic: string }[] = [
  { view: 'reused', key: 'reused', ic: 'hl-heart' },
  { view: 'weak', key: 'weak', ic: 'hl-alert' },
  { view: 'old', key: 'old', ic: 'clock' },
  { view: '2fa', key: 'missing2fa', ic: 'lock' },
  { view: 'http', key: 'http', ic: 'login' },
]
const flat = (r: HealthReport, k: keyof HealthReport): string[] => (k === 'reused' ? r.reused.flat() : (r[k] as string[]))

/** Items needing attention: each item counted once, however many checks it fails. */
export function issueCount(rep: HealthReport): number {
  return new Set([...rep.weak, ...rep.reused.flat(), ...rep.http, ...rep.missing2fa, ...rep.old, ...rep.breached]).size
}

const counts = new WeakMap<Ctx, number>() // the sidebar badge: fetched once per unlock, refreshed by a rerun
const asked = new WeakSet<Ctx>()
/** The Health row's count: cached per unlock; the first call asks the worker's report once and calls `redraw` when it lands. */
export function sideHealthCount(ctx: Ctx, redraw: () => void): number | undefined {
  if (!asked.has(ctx)) {
    asked.add(ctx)
    void ctx.pass.healthReport(ctx.vaults.map((v) => v.id)).then((rep) => { counts.set(ctx, issueCount(rep)); redraw() }).catch(() => { /* optional */ })
  }
  return counts.get(ctx)
}
let onCount: (() => void) | undefined
export const onHealthCount = (fn: () => void) => { onCount = fn }

const results = new WeakMap<Ctx, Result>() // one check per unlock; going into a list and back does not re-run it

/** Only logins with a saved password are ever inspected; cards, API keys and notes never count. */
const inspectable = (i: ItemRow['item']) => i.type === 'login' && i.fields.some((f) => f.kind === 'hidden' && f.value)

/** Share of inspected items (logins with a password) that are not flagged: 1 weak login + 3 cards -> inspected 1, flagged 1 -> 0. */
export function healthScore(inspected: number, flagged: number): number {
  if (inspected <= 0) return 100
  return Math.max(0, Math.round(100 * (1 - Math.min(flagged, inspected) / inspected)))
}

const flaggedIds = (r: HealthReport, inspected: Set<string>): number => {
  const bad = new Set<string>()
  for (const c of [...CATS.map((x) => x.key), 'breached'] as (keyof HealthReport)[]) flat(r, c).forEach((id) => { if (inspected.has(id)) bad.add(id) })
  return bad.size
}

const headline = (score: number) => t(score >= 90 ? 'health.h.good' : score >= 70 ? 'health.h.mostly' : score >= 40 ? 'health.h.attention' : 'health.h.risk')

function ring(score: number): HTMLElement {
  const ns = 'http://www.w3.org/2000/svg'
  const R = 28, C = 2 * Math.PI * R
  const svg = document.createElementNS(ns, 'svg')
  svg.setAttribute('viewBox', '0 0 64 64'); svg.setAttribute('width', '64'); svg.setAttribute('height', '64'); svg.setAttribute('aria-hidden', 'true')
  const mk = (cls: string, extra: Record<string, string>) => {
    const c = document.createElementNS(ns, 'circle')
    c.setAttribute('cx', '32'); c.setAttribute('cy', '32'); c.setAttribute('r', String(R)); c.setAttribute('fill', 'none'); c.setAttribute('stroke-width', '6')
    c.setAttribute('class', cls)
    for (const [k, v] of Object.entries(extra)) c.setAttribute(k, v)
    return c
  }
  svg.append(mk('hl-track', {}), mk('hl-arc', { 'stroke-dasharray': `${(C * score) / 100} ${C}`, 'stroke-linecap': 'round', transform: 'rotate(-90 32 32)' }))
  return h('div', { class: 'hl-ring' }, svg, h('b', {}, `${score}%`))
}

async function run(ctx: Ctx): Promise<Result> {
  const index = new Map<string, Entry>()
  const inspected = new Set<string>()
  for (const v of ctx.vaults) {
    const rows = v.id === ctx.vault.id ? (await ctx.load(), ctx.rows) : await ctx.pass.items(v.id)
    for (const row of rows) {
      if (row.item.trashed) continue
      index.set(row.id, { vault: v, row })
      if (inspectable(row.item)) inspected.add(row.id)
    }
  }
  const report = await ctx.pass.healthReport(ctx.vaults.map((v) => v.id))
  const r = { report, index, total: inspected.size, inspected, at: Date.now() }
  results.set(ctx, r)
  counts.set(ctx, issueCount(report)); onCount?.()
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
  const done = res && !busy
  const out: HTMLElement[] = [h('div', { class: 'hl-head' },
    h('div', { class: 'hl-titles' }, h('h2', {}, t('health.title')), h('p', { class: 'sub' }, t('health.caption'))),
    ...(done ? [h('button', { class: 'sm', type: 'button', onclick: go }, t('health.rerun'))] : []))]
  if (err) out.push(h('div', { class: 'error', role: 'alert' }, err))
  if (busy) {
    out.push(h('p', { class: 'sub', role: 'status' }, t('health.syncing')),
      h('progress', { class: 'hl-bar', 'aria-label': t('health.progress') }))
  } else if (!res) {
    out.push(h('p', { class: 'sub' }, t('health.intro')), h('button', { class: 'primary', type: 'button', onclick: go }, t('health.run')))
  }
  if (res && done) {
    const flagged = flaggedIds(res.report, res.inspected)
    const score = healthScore(res.total, flagged)
    out.push(
      h('div', { class: 'hl-score', role: 'img', 'aria-label': `${t('health.score')}: ${score}%` },
        ring(score),
        h('div', { class: 'hl-hl' }, h('b', {}, res.total ? headline(score) : t('health.empty')),
          h('span', { class: 'sub' }, t('health.checkedOn', { date: fmtDate(res.at) })))))
    const shown = [...CATS, { view: 'breached' as View, key: 'breached' as keyof HealthReport, ic: 'hl-shield' }]
      .map((c) => ({ c, n: flat(res.report, c.key).length })).filter((x) => x.n > 0)
    if (shown.length) {
      out.push(h('div', { class: 'hl-sec' }, t('health.toFix')),
        h('div', { class: 'group' }, ...shown.map(({ c, n }) => {
          const red = c.view === 'weak' || c.view === 'breached' || c.view === 'reused'
          return h('button', { class: 'row hl-cat', type: 'button', onclick: () => ctx.go({ k: 'health', view: c.view }) },
            h('span', { class: 'hl-ic' + (red ? ' bad' : '') }, icon(c.ic, 16)),
            h('span', { class: 'hl-name' }, t(`health.${c.view}.title`)),
            h('span', { class: 'cnt' }, String(n)),
            icon('chevron-right', 14))
        })))
    }
  }
  const nb = res ? res.report.breached.length : 0
  const sw = toggleSwitch({ label: t('health.breachRow'), checked: !!res && !busy, disabled: !!busy, onChange: () => go() })
  out.push(h('div', { class: 'hl-sec' }, t('health.breachSection')),
    h('div', { class: 'group' },
      h('div', { class: 'row hl-cat' }, h('span', { class: 'hl-ic' + (nb ? ' bad' : '') }, icon('hl-shield', 16)),
        h('span', { class: 'hl-name' }, h('b', {}, res ? (nb ? t('health.breachFound', { n: nb }) : t('health.breachNone')) : t('health.breachNotRun')),
          h('span', { class: 'sub hl-line' }, res ? t('health.lastChecked', { date: fmtDate(res.at) }) : t('health.breachNeverRun')))),
      h('label', { class: 'row hl-cat' }, h('span', { class: 'hl-name' }, t('health.breachRow')), sw)),
    h('p', { class: 'sub hl-privacy' }, t('health.privacy')))
  return out
}

function list(ctx: Ctx, res: Result, view: View): HTMLElement[] {
  const cat = view === 'breached' ? 'breached' : CATS.find((c) => c.view === view)!.key
  const groups: string[][] = cat === 'reused' ? res.report.reused : [flat(res.report, cat)]
  const out: HTMLElement[] = [
    h('button', { class: 'link hl-back', type: 'button', onclick: () => ctx.go({ k: 'health' }) }, icon('back', 16), t('health.back')),
    h('div', { class: 'hl-titles' }, h('h2', {}, t(`health.${view}.title`)), h('p', { class: 'sub' }, t('health.caption'))),
    callout({ tone: 'info', icon: 'hl-heart', title: t(`health.${view}.title`), body: t(`health.${view}.body`) }),
  ]
  const shown = groups.map((g) => g.map((id) => res.index.get(id)).filter((e): e is Entry => !!e)).filter((g) => g.length)
  if (!shown.length) out.push(h('p', { class: 'sub' }, t('health.allGood')))
  shown.forEach((g, i) => {
    if (cat === 'reused') out.push(h('div', { class: 'hl-sec' }, t('health.group', { n: i + 1 })))
    out.push(h('div', { class: 'group' }, ...g.map((e) => h('div', { class: 'row hl-row' },
      tile(e.row.item),
      h('span', { class: 'hl-txt' }, h('span', { class: 'hl-title' }, e.row.item.title),
        h('span', { class: 'hl-meta' }, e.row.item.fields.find((f) => f.kind !== 'hidden' && /user|email/i.test(f.name) && f.value)?.value ?? e.vault.name)),
      h('button', { class: 'pill warn hl-change', type: 'button', 'aria-label': t('health.changeLabel', { title: e.row.item.title }),
        onclick: async () => { if (e.vault.id !== ctx.vault.id) await ctx.setVault(e.vault); ctx.go({ k: 'edit', row: e.row, type: e.row.item.type }) } }, t('health.change'))))))
  })
  return out
}
