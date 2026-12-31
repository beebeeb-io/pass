// Password health (PM-25/25b): score, a list per category, an on-demand breach check. Classification and hashing run in
// core via PassApi; this file only draws and opens the editor.
import { mayWrite, type HealthReport, type ItemRow, type Vault } from '../pass.ts'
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
/** The line under the title: how many passwords need attention. */
export const attention = (n: number) => t(n === 1 ? 'health.attention.one' : 'health.attention', { n })
const flat = (r: HealthReport, k: keyof HealthReport): string[] => (k === 'reused' ? r.reused.flat() : (r[k] as string[]))

/** Items needing attention: each item counted once, however many checks it fails. */
export function issueCount(rep: HealthReport): number {
  return new Set([...rep.weak, ...rep.reused.flat(), ...rep.http, ...rep.missing2fa, ...rep.old, ...rep.breached]).size
}

const counts = new WeakMap<Ctx, number>() // the sidebar badge: fetched once per unlock, refreshed by a rerun
const asked = new WeakSet<Ctx>()
/** The Health row's count: cached per unlock; the first call after the open list is there asks the worker's report once and calls `redraw` when it lands. */
export function sideHealthCount(ctx: Ctx, redraw: () => void): number | undefined {
  if (ctx.listed && !asked.has(ctx)) {
    asked.add(ctx)
    void ctx.pass.healthReport(ctx.vaults.map((v) => v.id)).then((rep) => { counts.set(ctx, issueCount(rep)); redraw() }).catch(() => { /* optional */ })
  }
  return counts.get(ctx)
}
let onCount: (() => void) | undefined
export const onHealthCount = (fn: () => void) => { onCount = fn }

const results = new WeakMap<Ctx, Result>() // one check per unlock; going into a list and back does not re-run it
/** The check that runs now: `first` is its result without the breaches, `show` draws that on the page that is open. */
interface Running { p: Promise<Result>; first?: Result; show?: (r: Result) => void }
const running = new WeakMap<Ctx, Running>() // leaving the page and coming back joins it

/** Only logins with a saved password are ever inspected; cards, API keys and notes never count. */
const inspectable = (i: ItemRow['item']) => i.type === 'login' && i.fields.some((f) => f.kind === 'hidden' && f.value)

/** Share of inspected items (logins with a password) that are not flagged: 1 weak login + 3 cards -> inspected 1, flagged 1 -> 0. */
export function healthScore(inspected: number, flagged: number): number {
  if (inspected <= 0) return 100
  return Math.max(0, Math.round(100 * (1 - Math.min(flagged, inspected) / inspected)))
}

/** `first` gets the lists as soon as they are there; the breach lookups can take much longer. */
async function run(ctx: Ctx, again: boolean, first: (r: Result) => void): Promise<Result> {
  const index = new Map<string, Entry>()
  const inspected = new Set<string>()
  const open = ctx.vault.id // read first: Health can be opened while the list still loads
  for (const v of [...ctx.vaults].sort((a, b) => Number(b.id === open) - Number(a.id === open))) {
    if (v.id === ctx.vault.id) await ctx.load()
    const rows = v.id === ctx.vault.id ? ctx.rows : await ctx.pass.items(v.id) // another vault can be opened while it loads
    for (const row of rows) {
      if (row.item.trashed) continue
      index.set(row.id, { vault: v, row })
      if (inspectable(row.item)) inspected.add(row.id)
    }
  }
  const ids = ctx.vaults.map((v) => v.id)
  const local = await ctx.pass.healthLocal(ids).catch(() => undefined) // without it the page waits for the whole report, which says what is wrong
  if (local) first({ report: local, index, total: inspected.size, inspected, at: Date.now() })
  const report = await ctx.pass.healthReport(ids, again)
  const r = { report, index, total: inspected.size, inspected, at: Date.now() }
  results.set(ctx, r)
  counts.set(ctx, issueCount(report)); onCount?.()
  return r
}

export function healthPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const view = panel?.k === 'health' ? panel.view : undefined
  const root = h('section', { class: 'panel hl', 'aria-label': t('health.title') })
  const draw = (res?: Result, busy?: boolean, err?: string) => root.replaceChildren(...(view && res ? list(ctx, res, view, busy) : summary(ctx, res, busy, err, go)))
  const follow = async (x: Running) => {
    x.show = (r) => draw(r, true)
    draw(x.first, true)
    try { draw(await x.p) } catch (e) { draw(results.get(ctx), false, t('health.failed', { msg: ctx.fail(e) })) }
  }
  const go = (again: boolean) => {
    const now = running.get(ctx)
    if (now) return void follow(now)
    const x: Running = { p: undefined as unknown as Promise<Result> }
    x.p = run(ctx, again, (r) => { x.first = r; x.show?.(r) }).finally(() => running.delete(ctx))
    running.set(ctx, x)
    void follow(x)
  }
  if (!results.has(ctx) || running.has(ctx)) go(false)
  else draw(results.get(ctx))
  return root
}

function summary(ctx: Ctx, res: Result | undefined, busy: boolean | undefined, err: string | undefined, go: (again: boolean) => void): HTMLElement[] {
  const done = !!res && !busy
  const out: HTMLElement[] = [h('div', { class: 'hl-head' },
    h('div', { class: 'hl-titles' }, h('h2', {}, t('health.title')), h('p', { class: 'sub' }, res ? attention(issueCount(res.report)) : t('health.caption'))),
    ...(res ? [h('button', { class: 'sm', type: 'button', disabled: !done, onclick: () => go(true) }, t(done ? 'health.rerun' : 'health.checking'))] : []))]
  if (err) out.push(h('div', { class: 'error', role: 'alert' }, err))
  if (busy) {
    out.push(h('p', { class: 'sub', role: 'status' }, t(res ? 'health.breachRunning' : 'health.syncing')),
      h('progress', { class: 'hl-bar', 'aria-label': t('health.progress') }))
  } else if (!res) {
    out.push(h('p', { class: 'sub' }, t('health.syncing')))
  }
  if (res) out.push(...problems(ctx, res, !!busy))
  const nb = res ? res.report.breached.length : 0
  const sw = toggleSwitch({ label: t('health.breachRow'), checked: !!res || !!busy, disabled: !!busy, onChange: () => go(true) })
  const [title, sub] = breachText(res, !!busy, nb)
  out.push(h('div', { class: 'hl-sec' }, t('health.breachSection')),
    h('div', { class: 'group' },
      h('div', { class: 'row hl-cat' }, h('span', { class: 'hl-ic' + (nb ? ' bad' : '') }, icon('hl-shield', 16)),
        h('span', { class: 'hl-name' }, h('b', {}, title), h('span', { class: 'sub hl-line' }, sub))),
      h('label', { class: 'row hl-cat' }, h('span', { class: 'hl-name' }, t('health.breachRow')), sw)),
    h('p', { class: 'sub hl-privacy' }, t('health.privacy')))
  return out
}

/** The breach row's title and the line under it. While the check runs `res` is the result without the breaches, so it never says "none found". */
function breachText(res: Result | undefined, busy: boolean, nb: number): [string, string] {
  if (busy) return [t('health.breachRunning'), t(res ? 'health.breachRunningSub' : 'health.syncing')]
  if (!res) return [t('health.breachNotRun'), t('health.breachNeverRun')]
  const part = res.report.breachUnavailable // some passwords were not checked, so never "none found"
  return [nb ? t(nb === 1 ? 'health.breachFound.one' : 'health.breachFound', { n: nb }) : t(part ? 'health.breachUnfinished' : 'health.breachNone'),
    part ? t('health.breachUnfinishedSub') : t('health.lastChecked', { date: fmtDate(res.at) })]
}

function list(ctx: Ctx, res: Result, view: View, busy?: boolean): HTMLElement[] {
  const cat = view === 'breached' ? 'breached' : CATS.find((c) => c.view === view)!.key
  const groups: string[][] = cat === 'reused' ? res.report.reused : [flat(res.report, cat)]
  const out: HTMLElement[] = [
    h('button', { class: 'link hl-back', type: 'button', onclick: () => ctx.go({ k: 'health' }) }, icon('back', 16), t('health.back')),
    h('div', { class: 'hl-titles' }, h('h2', {}, t(`health.${view}.title`)), h('p', { class: 'sub' }, t('health.caption'))),
    callout({ tone: 'info', icon: 'hl-heart', title: t(`health.${view}.title`), body: t(`health.${view}.body`) }),
  ]
  const shown = groups.map((g) => g.map((id) => res.index.get(id)).filter((e): e is Entry => !!e)).filter((g) => g.length)
  if (!shown.length) out.push(h('p', { class: 'sub' }, t(busy && view === 'breached' ? 'health.breachRunning' : 'health.allGood')))
  shown.forEach((g, i) => {
    if (cat === 'reused') out.push(h('div', { class: 'hl-sec' }, t('health.group', { n: i + 1 })))
    out.push(h('div', { class: 'group' }, ...g.map((e) => h('div', { class: 'row hl-row' },
      tile(e.row.item),
      h('span', { class: 'hl-txt' }, h('span', { class: 'hl-title' }, e.row.item.title),
        h('span', { class: 'hl-meta' }, e.row.item.fields.find((f) => f.kind !== 'hidden' && f.kind !== 'otp' && /user|email/i.test(f.name) && f.value)?.value ?? e.vault.name)),
      ...(mayWrite(ctx.plan) ? [h('button', { class: 'pill warn hl-change', type: 'button', 'aria-label': t('health.changeLabel', { title: e.row.item.title }),
        onclick: async () => { if (e.vault.id !== ctx.vault.id) await ctx.setVault(e.vault, true); ctx.go({ k: 'edit', row: e.row, type: e.row.item.type }) } }, t('health.change'))] : [])))))
  })
  return out
}

const CARD_VIEWS: View[] = ['reused', 'weak', 'old']
const BADGES: View[] = ['reused', 'weak', 'old', 'http', '2fa', 'breached']

/** Page body (frame 36): three problem cards with counts, then one row per flagged item under its first problem, each with Fix. */
function problems(ctx: Ctx, res: Result, busy: boolean): HTMLElement[] {
  const rep = res.report
  const cards = CARD_VIEWS.map((v) => {
    const n = flat(rep, v === '2fa' ? 'missing2fa' : (v as keyof HealthReport)).length
    return h('button', { class: 'hl-card', type: 'button', onclick: () => ctx.go({ k: 'health', view: v }) },
      h('span', { class: 'hl-ic' + (v === 'old' ? '' : ' bad') }, icon('hl-shield', 16)),
      h('span', { class: 'hl-name' }, h('b', {}, t(`health.${v}.name`)), h('span', { class: 'sub hl-line' }, t(`health.${v}.sub`))),
      h('span', { class: 'hl-num' }, String(n)))
  })
  const seen = new Set<string>()
  const rows: HTMLElement[] = []
  const add = (view: View, ids: string[], badge: string) => {
    for (const id of ids) {
      const e = res.index.get(id)
      if (!e || seen.has(id)) continue
      seen.add(id)
      rows.push(h('div', { class: 'row hl-row' },
        tile(e.row.item),
        h('span', { class: 'hl-txt' }, h('span', { class: 'hl-title' }, e.row.item.title),
          h('span', { class: 'hl-meta' }, e.row.item.fields.find((f) => f.kind !== 'hidden' && f.kind !== 'otp' && /user|email/i.test(f.name) && f.value)?.value ?? e.vault.name)),
        h('span', { class: 'pill hl-badge ' + (view === 'old' || view === 'reused' ? 'warn' : 'bad') }, badge),
        ...(mayWrite(ctx.plan) ? [h('button', { class: 'sm hl-fix', type: 'button', 'aria-label': t('health.changeLabel', { title: e.row.item.title }),
          onclick: async () => { if (e.vault.id !== ctx.vault.id) await ctx.setVault(e.vault, true); ctx.go({ k: 'edit', row: e.row, type: e.row.item.type }) } }, t('health.fix'))] : [])))
    }
  }
  for (const g of rep.reused) add('reused', g, t('health.badge.reused', { n: g.length }))
  for (const v of BADGES.slice(1)) add(v, flat(rep, v === '2fa' ? 'missing2fa' : (v as keyof HealthReport)), t(`health.badge.${v}`))
  return [h('div', { class: 'hl-cards' }, ...cards), ...(rows.length ? [h('div', { class: 'group hl-rows' }, ...rows)] : rep.breachUnavailable || busy ? [] : [h('p', { class: 'sub' }, t('health.allGood'))])]
}
