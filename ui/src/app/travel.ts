// PM-26: travel mode. On hides every vault not marked safe; off asks the password (step-up).
import { h, icon, toast } from './dom.ts'
import type { Ctx, Panel } from './ctx.ts'
import { mayWrite, startVault, type PassApi, type Vault } from '../pass.ts'
import { t } from '../i18n.ts'
import { dialog, field, toggleSwitch } from './ui.ts'
import { newIn } from './plan.ts'
import { isWrongPassword } from '../rate-limit.ts'

/** Whether travel mode is on; undefined when that could not be checked. A server without the settings route has no travel mode. */
export const travelNow = (pass: PassApi): Promise<boolean | undefined> =>
  pass.travelState().catch((e) => (/^\s*http 404\b/i.test(e instanceof Error ? e.message : String(e)) ? false : undefined))

/** The vault list from core carries no travel flag, so the flags this session set are kept here. While travel mode is on the
 *  server lists only safe vaults, so every listed vault is safe then. */
const safeSet = new WeakMap<Ctx, Map<string, boolean>>()
const isSafe = (ctx: Ctx, v: Vault, on: boolean): boolean => v.travel_safe ?? safeSet.get(ctx)?.get(v.id) ?? on

/** Vaults hidden when travel mode went on, kept per session (keyed by the Pass api, which outlives lock and unlock): while on, the server lists only the safe ones. */
const hiddenCount = new WeakMap<object, number>()
let refocusLabel = ''

/** The note under the toggle. The hidden count is unknown after a page reload with travel already on: say it without a number. */
const noteBody = (on: boolean, hidden: number | undefined, notSafe: number): string =>
  on ? (hidden === undefined ? t('travel.on.body.unknown') : hidden === 1 ? t('travel.on.body.one') : t('travel.on.body', { n: String(hidden) })) : t('travel.off.body', { n: String(notSafe) })

const sw = (on: boolean, label: string, disabled: boolean, fn: (on: boolean) => void) => toggleSwitch({ label, checked: on, disabled, onChange: fn })
const kindIcon = (v: Vault) => (v.icon === 'users' || v.icon === 'building' ? v.icon : 'lock')

/** Asks the password, trades it for a step-up token and turns travel mode off. Resolves true when it is off, also when the dialog
 *  was closed while the server was already turning it off. */
export function confirmOff(ctx: Ctx): Promise<boolean> {
  return new Promise((resolve) => {
    const pw = h('input', { type: 'password', autocomplete: 'current-password', 'aria-label': t('travel.confirm.password'), placeholder: t('travel.confirm.password') }) as HTMLInputElement
    const f = field({ input: pw })
    const go = h('button', { class: 'primary', type: 'button' }, t('travel.confirm.go')) as HTMLButtonElement
    const cancel = h('button', { type: 'button' }, t('travel.confirm.cancel')) as HTMLButtonElement
    let sending = false // the server was asked: its answer decides, not Cancel
    const dlg = dialog({ title: t('travel.confirm.title'), body: [h('p', {}, t('travel.confirm.body')), f.el], actions: [cancel, go], focusFirst: pw, onClose: () => { if (!sending) resolve(false) } })
    dlg.el.classList.add('tv-dlg')
    cancel.addEventListener('click', () => dlg.close())
    const submit = async () => {
      if (!pw.value || go.disabled) return
      go.disabled = true
      f.setError()
      const say = (text: string) => { if (pw.isConnected) f.setError(text); else toast(text) }
      let token: string
      try { token = await ctx.pass.stepUp(pw.value) } catch (x) {
        const wrong = isWrongPassword(x)
        say(wrong ? t('travel.confirm.wrong') : ctx.fail(x))
        if (wrong) pw.value = ''
        go.disabled = false; pw.focus(); return
      }
      if (!pw.isConnected) return // closed while the password was checked: travel mode stays on
      sending = true
      try { await ctx.pass.travelSet(false, token); resolve(true); dlg.close() } catch (x) {
        sending = false
        say(ctx.fail(x)); go.disabled = false
        if (!pw.isConnected) resolve(false)
      }
    }
    go.addEventListener('click', () => void submit())
    pw.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); void submit() } })
  })
}

export function travelPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const body = h('div', { class: 'travel-body' }, h('p', { class: 'sub' }, t('travel.loading')))
  const root = h('div', { class: 'panel travel' }, h('h1', {}, t('travel.title')), body)

  // Core's session is one `&mut` object: a call made while another is in flight fails with "recursive use of an object". So run
  // the steps in order: reload the vaults, reload the items (setVault draws the sidebar too), and only then reopen this panel.
  const refresh = async () => { await ctx.reloadVaults(); await ctx.setVault(newIn(ctx) ?? startVault(ctx.vaults) ?? ctx.vault, true); ctx.go({ k: 'travel' }) }
  const failWith = (x: unknown) => { const e = h('div', { class: 'error', role: 'alert' }, ctx.fail(x)); body.prepend(e) }

  const draw = (on: boolean) => {
    const vaults: Vault[] = ctx.vaults
    const safeCount = vaults.filter((v) => isSafe(ctx, v, on)).length
    const canOn = safeCount > 0

    const main = (on || mayWrite(ctx.plan)) ? sw(on, t('travel.toggle.label'), !on && !canOn, async (next) => {
      try {
        if (next) { hiddenCount.set(ctx.pass, vaults.length - safeCount); await ctx.pass.travelSet(true); return void ctx.render() } // locked: the unlock screen reopens the session
        else {
          main!.checked = true
          if (!(await confirmOff(ctx))) return
          // another page by now: bring the vaults back in the sidebar and stay there
          if (!root.isConnected) { toast(t('travel.off.title')); await ctx.reloadVaults(); return void (await ctx.load()) }
        }
        await refresh()
      } catch (x) { main!.checked = on; failWith(x) }
    }) : undefined
    const top = h('div', { class: 'tv-card' }, h('div', { class: 'tv-row' },
      h('span', { class: 'tv-ic' }, icon('plane', 16)),
      h('span', { class: 'tv-tx' }, t('travel.title'), h('small', {}, t('travel.toggle.sub'))), ...(main ? [main] : [])))

    const note = h('div', { class: 'tv-note', role: 'status' }, icon('plane', 16),
      h('span', {}, h('strong', {}, t(on ? 'travel.on.title' : 'travel.off.title')), noteBody(on, hiddenCount.get(ctx.pass), vaults.length - safeCount)))

    const rows = vaults.map((v) => {
      const name = v.name || t('travel.vault.default')
      const safeNow = isSafe(ctx, v, on)
      const last = on && safeNow && safeCount === 1
      let toggle: ReturnType<typeof sw> | undefined
      if (mayWrite(ctx.plan)) toggle = sw(safeNow, t('travel.safe.toggle', { name }), last, async (safe) => {
        const tg = toggle
        if (!tg) return
        tg.disabled = true
        try {
          await ctx.pass.vaultTravelSafe(v.id, safe)
          const m = safeSet.get(ctx) ?? new Map<string, boolean>(); m.set(v.id, safe); safeSet.set(ctx, m)
          refocusLabel = t('travel.safe.toggle', { name }); await refresh() } catch (x) { tg.checked = !safe; tg.disabled = false; failWith(x) }
      })
      const sub = safeNow ? t('travel.safe.yes') : t(on ? 'travel.safe.no' : 'travel.safe.pending')
      return h('div', { class: 'tv-row' }, h('span', { class: 'tv-ic' }, icon(kindIcon(v), 16)),
        h('span', { class: 'tv-tx' }, name, h('small', {}, last ? t('travel.safe.last') : sub)), ...(toggle ? [toggle] : []))
    })

    body.replaceChildren(top, note,
      h('h2', { class: 'tv-sec' }, t('travel.safe.section')),
      h('div', { class: 'tv-card' }, ...rows),
      ...(!on && !canOn ? [h('p', { class: 'tv-foot' }, t('travel.safe.none'))] : []),
      h('p', { class: 'tv-foot' }, t('travel.foot')))
    if (refocusLabel) { (root.querySelector(`[aria-label="${CSS.escape(refocusLabel)}"]`) as HTMLElement | null)?.focus(); refocusLabel = '' }
  }

  void ctx.pass.travelState().then(draw, (x) => body.replaceChildren(h('div', { class: 'error', role: 'alert' }, ctx.fail(x))))
  return root
}
