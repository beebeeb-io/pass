// Wizard step 6 (AutoFill): the AutoFill switches of Settings in plain words, the never-offer list editable here, and a preview of
// the in-page card. Every change is saved straight away through the same settings the Settings page reads (Interfaces "Settings model").
import { h, icon } from '../../../ui/src/app/dom.ts'
import { toggleSwitch } from '../../../ui/src/app/ui.ts'
import type { Autofill } from '../../../ui/src/pass/types.ts'
import { normHost } from '../../../ui/src/pass/types.ts'
import type { WizardCtx } from './index.ts'

type SwitchKey = 'enabled' | 'offerSave' | 'suggestOtp'
/** [what it controls, icon, title, one plain line]. "Offer to save and update" drives both offerSave and offerUpdate. */
export const ROWS: [SwitchKey, string, string, string][] = [
  ['enabled', 'key', 'Suggestions in login fields', 'A card opens when you focus a field'],
  ['offerSave', 'shield', 'Offer to save and update', 'After you submit a form'],
  ['suggestOtp', 'lock', 'Suggest 2FA codes', 'Top right, when a code field appears'],
]

/** Applies one switch to the settings object; the save and the update offer travel together. */
export function withSwitch(cur: Autofill, k: SwitchKey, on: boolean): Autofill {
  return k === 'offerSave' ? { ...cur, offerSave: on, offerUpdate: on } : { ...cur, [k]: on }
}
/** What the Done step says about this step. */
export function summaryLine(a: Autofill): string {
  const on = [a.enabled && 'suggestions', a.offerSave && 'save offers', a.suggestOtp && '2FA codes'].filter(Boolean) as string[]
  const skip = a.never.length ? ', ' + a.never.length + (a.never.length === 1 ? ' site' : ' sites') + ' skipped' : ''
  return (on.length ? 'On: ' + on.join(', ') : 'All off') + skip
}

const CSS = `
.wz-af-rows { border-radius: var(--r-l); background: var(--surface-lift); box-shadow: var(--elev-card); padding: 0 18px; }
.wz-af-row { display: flex; align-items: center; gap: 14px; min-height: 66px; color: var(--ink-3); }
.wz-af-row + .wz-af-row { box-shadow: 0 -1px 0 var(--hairline); }
.wz-af-row .col { flex: 1; min-width: 0; } .wz-af-row b { display: block; font-size: 15px; font-weight: 600; color: var(--ink); }
.wz-af-row small { display: block; font-size: 12.5px; color: var(--ink-3); margin-top: 2px; }
.wz-never { margin-top: 24px; } .wz-never > span { font-size: 13px; color: var(--ink-3); }
.wz-chips { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px; }
.wz-chip { height: 32px; padding: 0 6px 0 14px; border-radius: 999px; display: inline-flex; align-items: center; gap: 4px; background: var(--cp-bg); box-shadow: var(--cp-sh); color: var(--ink); font-size: 14px; font-weight: 500; }
.wz-chip button { width: 24px; height: 24px; min-height: 0; padding: 0; border: 0; background: transparent; border-radius: 50%; color: var(--ink-3); display: grid; place-items: center; }
.wz-chip button:hover { color: var(--ink); background: var(--sel); }
.wz-addsite { height: 32px; display: inline-flex; align-items: center; gap: 6px; padding: 0 14px 0 10px; border-radius: 999px; background: var(--well); box-shadow: var(--well-sh); color: var(--ink-3); }
.wz-addsite input { height: auto; width: 150px; padding: 0; border: 0; background: transparent; box-shadow: none; outline: none; font-size: 14px; color: var(--ink); }
.wz-af-prev { width: 380px; }
.wz-af-prev .pg { border-radius: var(--r-l); background: oklch(0.95 0.004 260); height: 300px; overflow: hidden; box-shadow: var(--elev-card); }
.wz-af-prev .bar { height: 26px; background: oklch(0.88 0.006 260); }
.wz-af-prev .form { margin: 24px; padding: 20px 16px; border-radius: 10px; background: #fff; color: oklch(0.2 0.01 260); height: 150px; }
.wz-af-prev .form b { display: block; font-size: 14px; margin-bottom: 12px; } .wz-af-prev .form small { font-size: 11px; }
.wz-af-prev .inp { height: 30px; border-radius: 8px; border: 1.5px solid oklch(0.62 0.1 200); margin-top: 4px; background: #fff; }
.wz-af-prev .card { position: absolute; left: 40px; right: -4px; top: 108px; display: flex; align-items: center; gap: 10px; padding: 8px; border-radius: 12px; background: oklch(0.22 0.006 70); color: #fff; box-shadow: 0 18px 36px -10px oklch(0 0 0 / 0.5); }
.wz-af-prev .fav { width: 30px; height: 30px; border-radius: 8px; background: oklch(0.55 0.09 185); display: grid; place-items: center; flex: none; }
.wz-af-prev .card b { display: block; font-size: 13px; color: #fff; margin: 0; } .wz-af-prev .card small { color: oklch(0.7 0.01 70); font-size: 11.5px; }
.wz-af-prev .card kbd { margin-left: auto; font: 11px var(--mono); padding: 3px 7px; border-radius: 6px; background: oklch(0.32 0.006 70); }
.wz-af-prev .wrap { position: relative; } .wz-af-prev p { text-align: center; color: var(--ink-3); font-size: 13px; margin: 16px 0 0; }
`
export function injectCss(id: string, css: string): void {
  if (typeof document === 'undefined' || document.getElementById(id)) return
  const s = document.createElement('style'); s.id = id; s.textContent = css; document.head.append(s)
}

function preview(): HTMLElement {
  return h('div', { class: 'wz-vis' }, h('div', { class: 'wz-af-prev', 'aria-hidden': 'true' },
    h('div', { class: 'wrap' },
      h('div', { class: 'pg' }, h('div', { class: 'bar' }), h('div', { class: 'form' }, h('b', {}, 'Sign in to your console'), h('small', {}, 'Email'), h('div', { class: 'inp' }))),
      h('div', { class: 'card' }, h('span', { class: 'fav' }, icon('lock', 15)), h('div', {}, h('b', {}, 'guus@beebeeb.io'), h('small', {}, 'Tidewell')), h('kbd', {}, '\u21b5'))),
    h('p', {}, 'What you will see on a login page.')))
}

export function step(w: WizardCtx): HTMLElement {
  injectCss('wz-autofill-css', CSS)
  const { pass } = w
  let cur: Autofill | undefined
  const rows = h('div', { class: 'wz-af-rows' })
  const never = h('div', { class: 'wz-never' })
  const err = h('div', { class: 'wz-err', role: 'alert', hidden: true })
  const save = async (next: Autofill): Promise<void> => {
    err.hidden = true
    try { await pass.setSetting('autofill', next); cur = next; w.summary.autofill = summaryLine(next) } catch (e) { err.textContent = (e as Error).message || 'Could not save that.'; err.hidden = false }
  }
  async function drawNever(): Promise<void> {
    let list: string[] = []
    try { list = await pass.neverOfferList() } catch { /* an empty list is drawn */ }
    const input = h('input', { type: 'text', placeholder: 'Add a site', 'aria-label': 'Add a site', autocomplete: 'off' }) as HTMLInputElement
    const form = h('form', { class: 'wz-addsite' }, icon('plus', 14), input)
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      if (!normHost(input.value)) return
      try { await pass.setNeverOffer(input.value, true) } catch (e) { err.textContent = (e as Error).message; err.hidden = false }
      await drawNever()
    })
    never.replaceChildren(h('span', {}, 'Never offer on these sites'),
      h('div', { class: 'wz-chips' },
        ...list.map((s) => h('span', { class: 'wz-chip' }, s, h('button', { type: 'button', 'aria-label': 'Offer on ' + s + ' again',
          onclick: async () => { try { await pass.setNeverOffer(s, false) } catch { /* redrawn below */ } await drawNever() } }, icon('x', 12)))),
        form))
    if (cur) { cur = { ...cur, never: list }; w.summary.autofill = summaryLine(cur) }
  }
  void (async () => {
    try { cur = await pass.getSetting('autofill') } catch { cur = undefined }
    const base = cur
    if (!base) { rows.replaceChildren(h('div', { class: 'wz-err', role: 'alert' }, 'Could not read your AutoFill settings.')); return }
    rows.replaceChildren(...ROWS.map(([k, ic, title, sub]) => {
      const sw = toggleSwitch({ label: title, checked: !!base[k], onChange: (on) => void save(withSwitch(cur ?? base, k, on)) })
      return h('div', { class: 'wz-af-row' }, icon(ic, 18), h('div', { class: 'col' }, h('b', {}, title), h('small', {}, sub)), sw)
    }))
    w.summary.autofill = summaryLine(base)
    await drawNever()
  })()
  return h('div', { class: 'wz-split' },
    h('div', { class: 'wz-cl' }, h('div', {},
      h('h1', {}, 'Choose how AutoFill behaves.'),
      h('p', { class: 'wz-lead' }, 'Pass suggests in the field you are using, and fills with one click.'),
      rows, never, err,
      h('div', { class: 'wz-acts' },
        h('button', { class: 'wz-pbtn', type: 'button', onclick: () => w.next() }, 'Continue'),
        h('button', { class: 'wz-ghost', type: 'button', onclick: () => w.back() }, 'Back')))),
    preview())
}
