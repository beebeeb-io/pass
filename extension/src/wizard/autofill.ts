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
  ['suggestOtp', 'lock', 'Suggest two-factor authentication codes', 'Top right, when a code field appears'],
]

/** Applies one switch to the settings object; the save and the update offer travel together. */
export function withSwitch(cur: Autofill, k: SwitchKey, on: boolean): Autofill {
  return k === 'offerSave' ? { ...cur, offerSave: on, offerUpdate: on } : { ...cur, [k]: on }
}
/** What the Done step says about this step. */
export function summaryLine(a: Autofill): string {
  const on = [a.enabled && 'suggestions', a.offerSave && 'save offers', a.suggestOtp && 'two-factor codes'].filter(Boolean) as string[]
  const skip = a.never.length ? ', ' + a.never.length + (a.never.length === 1 ? ' site' : ' sites') + ' skipped' : ''
  return (on.length ? 'On: ' + on.join(', ') : 'All off') + skip
}


function preview(): HTMLElement {
  return h('div', { class: 'wz-vis' }, h('div', { class: 'wz-af-prev', 'aria-hidden': 'true' },
    h('div', { class: 'wrap' },
      h('div', { class: 'pg' }, h('div', { class: 'bar' }), h('div', { class: 'form' }, h('b', {}, 'Sign in to your console'), h('small', {}, 'Email'), h('div', { class: 'inp' }))),
      h('div', { class: 'card' }, h('span', { class: 'fav' }, icon('lock', 15)), h('div', {}, h('b', {}, 'guus@beebeeb.io'), h('small', {}, 'Tidewell')), h('kbd', {}, '\u21b5'))),
    h('p', {}, 'What you will see on a login page.')))
}

export function step(w: WizardCtx): HTMLElement {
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
