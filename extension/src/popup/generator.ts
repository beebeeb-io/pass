import { DEFAULT_GEN } from '../../../ui/src/pass.ts'
import type { GenOptions } from '../../../ui/src/pass.ts'
import { strengthOf } from '../../../ui/src/app/generator.ts'
import { readablePassword } from '../../../ui/src/app/pwtext.ts'
import { segmented, strengthMeter, toggleSwitch } from '../../../ui/src/app/ui.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, icon, iconBtn, show, toast, track, st, lockBtn, errText } from './common.ts'
import { go } from './router.ts'

type GenMode = 'password' | 'passphrase' | 'pin'
const MODES: [GenMode, string][] = [['password', 'Password'], ['passphrase', 'Passphrase'], ['pin', 'PIN']]
const SEPS: [string, string][] = [['-', 'hyphen'], ['.', 'period'], [' ', 'space'], ['_', 'underscore']]

/** The shared generator sheet (ui/styles/generator.css, copied flat next to popup.css by the build). */
function useSheet() {
  if (typeof document === 'undefined' || document.querySelector('link[data-gen]')) return
  const l = document.createElement('link')
  l.rel = 'stylesheet'; l.href = 'generator.css'; l.dataset.gen = '1'
  document.head.append(l)
}

/** Frames 25-27. `onUse` is the editor's hook: "Use this password" hands the value back and returns there. Without it the button copies. */
export function generatorScreen(back: () => void, onUse?: (value: string) => void) {
  useSheet()
  st.onEsc = back
  track('generator')
  let mode: GenMode = 'password'
  const o: GenOptions = { ...DEFAULT_GEN }
  let words = 5, sep = 0, cap = false, num = true, pinLen = 6, value = '', seq = 0
  const out = h('div', { class: 'gen-out gen-value', 'aria-live': 'polite', 'aria-label': 'Generated password' })
  const meter = h('div', { class: 'gen-meter' }, strengthMeter(0, ''))
  const note = h('div', { class: 'gen-note', hidden: '' })
  const err = h('div', { class: 'error', hidden: '' })
  const tabs = h('div', { class: 'gen-tabs' })
  const opts = h('div', { class: 'gen-opts' })
  const setMeter = (s: 0 | 1 | 2 | 3 | 4, label: string) => meter.replaceChildren(strengthMeter(s, label))

  const make = async () => {
    const my = ++seq
    err.setAttribute('hidden', '')
    try {
      let v: string
      if (mode === 'password') v = await pass.generate(o)
      else if (mode === 'passphrase') v = await pass.generatePassphrase(words, SEPS[sep]![0], cap, num)
      else v = await pass.generatePin(pinLen)
      if (my !== seq) return
      value = v
      out.classList.toggle('gen-pin', mode === 'pin')
      out.replaceChildren(readablePassword(v))
      let bits: number
      try { bits = mode === 'password' ? await pass.entropy(o) : (await pass.strength(v)).bits } catch { bits = NaN }
      if (my !== seq) return
      if (!Number.isFinite(bits)) return setMeter(0, '')
      const s = strengthOf(bits)
      setMeter(s.level as 1 | 2 | 3 | 4, `${s.word}, ${Math.round(bits)} bits`)
    } catch (e) {
      if (my !== seq) return
      value = ''; out.replaceChildren()
      err.textContent = errText(e); err.removeAttribute('hidden')
    }
  }
  const slider = (label: string, min: number, max: number, get: () => number, set: (n: number) => void) => {
    const val = h('span', { class: 'gen-val' }, String(get()))
    const r = h('input', { type: 'range', min: String(min), max: String(max), value: String(get()), 'aria-label': label, class: 'gen-range' })
    const fill = () => r.style.setProperty('--fill', `${((Number(r.value) - min) / (max - min)) * 100}%`)
    fill()
    r.addEventListener('input', () => { const n = Number(r.value); set(n); val.textContent = String(n); fill(); void make() })
    return h('div', { class: 'gen-slider' }, h('div', { class: 'gen-slider-top' }, h('span', {}, label), val), r)
  }
  const classes = () => o.lower || o.upper || o.digits || o.symbols
  const toggle = (label: string, get: () => boolean, set: (b: boolean) => void, guard?: () => boolean, sub?: HTMLElement) => {
    const sw = toggleSwitch({ label, checked: get(), onChange: (v) => { set(v); if (guard && !guard()) { set(true); sw.checked = true } void make() } })
    return h('label', { class: 'gen-opt' }, sub ? h('span', { class: 'gen-lbl' }, h('span', {}, label), sub) : h('span', {}, label), sw)
  }
  const drawOpts = () => {
    note.textContent = mode === 'pin' ? 'Fine for a lock screen, not for a site password.' : ''
    note.toggleAttribute('hidden', mode !== 'pin')
    opts.replaceChildren(...(mode === 'password' ? [
      slider('Length', 8, 40, () => o.length, (n) => { o.length = n }),
      h('div', { class: 'gen-group' },
        toggle('Capitals A to Z', () => o.upper, (b) => { o.upper = b }, classes),
        toggle('Lowercase a to z', () => o.lower, (b) => { o.lower = b }, classes),
        toggle('Numbers 0 to 9', () => o.digits, (b) => { o.digits = b }, classes),
        toggle('Symbols ! # @ -', () => o.symbols, (b) => { o.symbols = b }, classes),
        h('div', { class: 'gen-ambig' }, toggle('Avoid look-alikes', () => o.avoidAmbiguous, (b) => { o.avoidAmbiguous = b }, undefined,
          h('span', { class: 'gen-removed', 'aria-hidden': 'true' }, 'l 1 I O 0 o'))))]
      : mode === 'passphrase' ? [
        slider('Words', 3, 10, () => words, (n) => { words = n }),
        h('div', { class: 'gen-group' },
          h('div', { class: 'gen-opt' }, h('span', {}, 'Separator'),
            h('button', { class: 'chip', type: 'button', 'aria-label': 'Separator', onclick: (ev: Event) => { sep = (sep + 1) % SEPS.length; (ev.currentTarget as HTMLElement).textContent = SEPS[sep]![1]; void make() } }, SEPS[sep]![1])),
          toggle('Capitalise words', () => cap, (b) => { cap = b }),
          toggle('Add a number', () => num, (b) => { num = b }))]
      : [slider('Digits', 4, 12, () => pinLen, (n) => { pinLen = n })]))
  }
  tabs.append(segmented<GenMode>({ label: 'Type', value: mode, options: MODES.map(([value, label]) => ({ value, label })),
    onChange: (m) => { mode = m; label(); value = ''; out.replaceChildren(); out.classList.toggle('gen-pin', m === 'pin'); drawOpts(); void make() } }))
  tabs.firstElementChild?.classList.add('full')

  const useBtn = h('button', { class: 'primary gen-use', type: 'button', onclick: () => {
    if (!value) return
    if (onUse) { const v = value; value = ''; seq++; out.replaceChildren(); onUse(v) }
    else void navigator.clipboard.writeText(value).then(() => pass.touch()).then(() => toast('Copied'))
  } })
  const noun = () => (mode === 'pin' ? 'PIN' : mode === 'passphrase' ? 'passphrase' : 'password')
  const label = () => { useBtn.textContent = onUse ? `Use this ${noun()}` : `Copy ${noun()}` }
  label()
  const regen = iconBtn('gen', 'Regenerate', () => void make())
  const copy = iconBtn('copy', 'Copy', () => { if (value) void navigator.clipboard.writeText(value).then(() => pass.touch()).then(() => toast('Copied')) })
  show(h('div', { class: 'bar' }, h('button', { class: 'ib back', type: 'button', title: 'Back', 'aria-label': 'Back', onclick: back }, icon('back')), h('div', { class: 'bar-title' }, 'Generator'), h('span', { class: 'bar-gap', 'aria-hidden': 'true' })),
    h('div', { class: 'gen-body' }, tabs,
      h('div', { class: 'gen-result' }, h('div', { class: 'gen-valrow' }, out, h('div', { class: 'gen-ibs' }, regen, copy)), meter, note, err),
      h('div', { class: 'gen-optcard' }, opts), h('div', { class: 'gen-bottom' }, useBtn)))
  drawOpts()
  void make()
}

export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  generatorScreen(() => void go({ ...v, screen: 'list', itemId: undefined }))
}
