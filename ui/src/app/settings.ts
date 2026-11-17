import { AUTOLOCK_CHOICES } from '../pass.ts'
import type { Ctx } from './ctx.ts'
import { h, iconBtn, toast } from './dom.ts'

export function settingsPanel(ctx: Ctx): HTMLElement {
  const { pass } = ctx
  const wrap = h('div', { class: 'panel' })
  const draw = async () => {
    let min = 15, never: string[] = []
    try { [min, never] = await Promise.all([pass.autoLockMinutes(), pass.neverOfferList()]) } catch { /* shown empty */ }
    const sel = h('select', { 'aria-label': 'Auto-lock after' }, ...AUTOLOCK_CHOICES.map((m) =>
      h('option', { value: String(m), selected: m === min }, m < 60 ? `${m} minutes` : m === 60 ? '1 hour' : `${m / 60} hours`)))
    sel.addEventListener('change', async () => { await pass.setAutoLockMinutes(Number(sel.value)); toast('Saved') })
    const add = h('input', { type: 'text', placeholder: 'example.com', 'aria-label': 'Site', autocomplete: 'off' })
    const addForm = h('form', { class: 'ed-line' }, add, h('button', { type: 'submit' }, 'Add site'))
    addForm.addEventListener('submit', async (ev) => { ev.preventDefault(); if (add.value.trim()) { await pass.setNeverOffer(add.value, true); void draw() } })
    wrap.replaceChildren(h('h1', {}, 'Settings'),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Auto-lock'), sel,
        h('p', { class: 'sub' }, 'Pass locks itself after this long without use. Unlocking needs your password again.')),
      h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Never offer on these sites'),
        h('p', { class: 'sub' }, 'No fill menu and no save prompt on them.'),
        ...(never.length ? [h('div', { class: 'group' }, ...never.map((s) => h('div', { class: 'row static' }, h('span', { class: 'txt' }, h('span', { class: 't' }, s)),
          iconBtn('trash', `Offer on ${s} again`, async () => { await pass.setNeverOffer(s, false); void draw() }))))] : [h('div', { class: 'empty' }, 'No sites')]),
        addForm))
  }
  void draw()
  return wrap
}
