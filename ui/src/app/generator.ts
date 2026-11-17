import { DEFAULT_GEN } from '../pass.ts'
import type { GenOptions } from '../pass.ts'
import { copyText } from './clipboard.ts'
import type { Ctx } from './ctx.ts'
import { h, iconBtn } from './dom.ts'
import { genLengthOk, strengthLabel } from './model.ts'

export function generatorPanel(ctx: Ctx): HTMLElement {
  const { pass } = ctx
  const o: GenOptions = { ...DEFAULT_GEN }
  const out = h('div', { class: 'v big gen-out', 'aria-live': 'polite' })
  const meter = h('p', { class: 'sub' })
  const err = h('div', { class: 'error', hidden: true })
  let value = ''
  const make = async () => {
    err.setAttribute('hidden', '')
    try {
      value = await pass.generate(o)
      out.textContent = value
      meter.textContent = strengthLabel(await pass.entropy(o))
    } catch (e) { err.textContent = ctx.fail(e); err.removeAttribute('hidden') }
  }
  const len = h('input', { type: 'range', min: '8', max: '40', value: String(o.length), 'aria-label': 'Length' })
  const lenLabel = h('span', {}, String(o.length))
  len.addEventListener('input', () => { o.length = Number(len.value); lenLabel.textContent = len.value; if (genLengthOk(o.length)) void make() })
  const box = (key: 'lower' | 'upper' | 'digits' | 'symbols', text: string) => {
    const c = h('input', { type: 'checkbox' }); c.checked = o[key]
    c.addEventListener('change', () => { o[key] = c.checked; if (!(o.lower || o.upper || o.digits || o.symbols)) { o[key] = true; c.checked = true } void make() })
    return h('label', { class: 'ed-hide' }, c, text)
  }
  void make()
  return h('div', { class: 'panel' }, h('h1', {}, 'Password generator'), h('p', { class: 'sub' }, 'Made on this device. Nothing is sent anywhere.'),
    h('div', { class: 'box gen' }, out, h('div', { class: 'actions' }, iconBtn('gen', 'New password', () => void make()), iconBtn('copy', 'Copy', () => { if (value) void copyText(pass, value, 'Password') }))),
    meter, err,
    h('label', { class: 'range' }, h('span', {}, 'Length ', lenLabel), len),
    h('div', { class: 'opts' }, box('lower', 'a-z'), box('upper', 'A-Z'), box('digits', '0-9'), box('symbols', '!@#')))
}
