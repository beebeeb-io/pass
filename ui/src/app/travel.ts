// PM-26: travel mode. On hides every vault not marked safe; off asks the password (step-up).
import { h, icon } from './dom.ts'
import type { Ctx, Panel } from './ctx.ts'
import type { Vault } from '../pass.ts'
import { t } from '../i18n.ts'

/** The vault list from core carries no travel flag, so the flags this session set are kept here. While travel mode is on the
 *  server lists only safe vaults, so every listed vault is safe then. */
const safeSet = new WeakMap<Ctx, Map<string, boolean>>()
const isSafe = (ctx: Ctx, v: Vault, on: boolean): boolean => v.travel_safe ?? safeSet.get(ctx)?.get(v.id) ?? on

const sw = (on: boolean, label: string, disabled: boolean, fn: (on: boolean) => void) => {
  const el = h('input', { class: 'tv-switch', type: 'checkbox', role: 'switch', 'aria-label': label, disabled }) as HTMLInputElement
  el.checked = on
  el.addEventListener('change', () => fn(el.checked))
  return el
}

/** Asks the password, trades it for a step-up token and turns travel mode off. Resolves true when done. */
function confirmOff(ctx: Ctx): Promise<boolean> {
  return new Promise((resolve) => {
    const prev = document.activeElement as HTMLElement | null
    const pw = h('input', { type: 'password', autocomplete: 'current-password', 'aria-label': t('travel.confirm.password'), placeholder: t('travel.confirm.password') }) as HTMLInputElement
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    const go = h('button', { class: 'primary', type: 'submit' }, t('travel.confirm.go'))
    const cancel = h('button', { type: 'button' }, t('travel.confirm.cancel'))
    const form = h('form', { role: 'dialog', 'aria-modal': 'true', 'aria-label': t('travel.confirm.title') },
      h('h3', {}, t('travel.confirm.title')), h('p', {}, t('travel.confirm.body')), pw, err, h('div', { class: 'tv-btns' }, cancel, go))
    const o = h('div', { class: 'tv-modal' }, form)
    const done = (ok: boolean) => { o.remove(); prev?.focus?.(); resolve(ok) }
    cancel.addEventListener('click', () => done(false))
    o.addEventListener('keydown', (e) => { if (e.key === 'Escape') done(false) })
    o.addEventListener('pointerdown', (e) => { if (e.target === o) done(false) })
    form.addEventListener('submit', async (e) => {
      e.preventDefault()
      if (!pw.value) return
      go.disabled = true
      err.hidden = true
      let token: string
      try { token = await ctx.pass.stepUp(pw.value) } catch { err.hidden = false; err.textContent = t('travel.confirm.wrong'); go.disabled = false; pw.select(); return }
      try { await ctx.pass.travelSet(false, token); done(true) } catch (x) { err.hidden = false; err.textContent = ctx.fail(x); go.disabled = false }
    })
    document.body.append(o)
    pw.focus()
  })
}

export function travelPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const body = h('div', { class: 'travel-body' }, h('p', { class: 'sub' }, t('travel.loading')))
  const root = h('div', { class: 'panel travel' }, h('h1', {}, t('travel.title')), body)

  // Core's session is one `&mut` object: a call made while another is in flight fails with "recursive use of an object". So run
  // the steps in order: reload the vaults, reload the items (setVault draws the sidebar too), and only then reopen this panel.
  const refresh = async () => { await ctx.reloadVaults(); await ctx.setVault(ctx.vault); ctx.go({ k: 'travel' }) }
  const failWith = (x: unknown) => { const e = h('div', { class: 'error', role: 'alert' }, ctx.fail(x)); body.prepend(e) }

  const draw = (on: boolean) => {
    const vaults: Vault[] = ctx.vaults
    const safeCount = vaults.filter((v) => isSafe(ctx, v, on)).length
    const canOn = safeCount > 0

    const main = sw(on, t('travel.toggle.label'), !on && !canOn, async (next) => {
      try {
        if (next) { await ctx.pass.travelSet(true); return void ctx.render() } // locked: the unlock screen reopens the session
        else if (!(await confirmOff(ctx))) { return void (main.checked = true) }
        await refresh()
      } catch (x) { main.checked = on; failWith(x) }
    })
    const top = h('div', { class: 'tv-card' }, h('div', { class: 'tv-row' },
      h('span', { class: 'tv-ic' }, icon('login', 16)),
      h('span', { class: 'tv-tx' }, t('travel.title'), h('small', {}, t('travel.toggle.sub'))), main))

    const note = h('div', { class: 'tv-note', role: 'status' }, icon('login', 16),
      h('span', {}, h('strong', {}, t(on ? 'travel.on.title' : 'travel.off.title')), t(on ? 'travel.on.body' : 'travel.off.body')))

    const rows = vaults.map((v) => {
      const name = v.name || t('travel.vault.default')
      const safeNow = isSafe(ctx, v, on)
      const last = on && safeNow && safeCount === 1
      const toggle = sw(safeNow, t('travel.safe.toggle', { name }), last, async (safe) => {
        toggle.disabled = true
        try {
          await ctx.pass.vaultTravelSafe(v.id, safe)
          const m = safeSet.get(ctx) ?? new Map<string, boolean>(); m.set(v.id, safe); safeSet.set(ctx, m)
          await refresh() } catch (x) { toggle.checked = !safe; toggle.disabled = false; failWith(x) }
      })
      const sub = safeNow ? t('travel.safe.yes') : t(on ? 'travel.safe.no' : 'travel.safe.pending')
      return h('div', { class: 'tv-row' }, h('span', { class: 'tv-ic' }, icon(v.icon && v.icon !== '' ? v.icon : 'vault', 16)),
        h('span', { class: 'tv-tx' }, name, h('small', {}, last ? t('travel.safe.last') : sub)), toggle)
    })

    body.replaceChildren(top, note,
      h('h2', { class: 'tv-sec' }, t('travel.safe.section')),
      h('div', { class: 'tv-card' }, ...rows),
      ...(!on && !canOn ? [h('p', { class: 'tv-foot' }, t('travel.safe.none'))] : []),
      h('p', { class: 'tv-foot' }, t('travel.foot')))
  }

  void ctx.pass.travelState().then(draw, (x) => body.replaceChildren(h('div', { class: 'error', role: 'alert' }, ctx.fail(x))))
  return root
}
