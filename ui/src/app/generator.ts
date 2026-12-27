import { DEFAULT_GEN } from '../pass.ts'
import { writable } from './plan.ts'
import type { GenOptions } from '../pass.ts'
import { blankItem } from '../edit.ts'
import { t } from '../i18n.ts'
import { copyText } from './clipboard.ts'
import { readablePassword } from './pwtext.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, iconBtn } from './dom.ts'
import { segmented, strengthMeter, toggleSwitch } from './ui.ts'

type Mode = 'random' | 'passphrase' | 'pin'
const MODES: Mode[] = ['random', 'passphrase', 'pin']

/** Strength word and meter level (1-4) for a bit count. */
export function strengthOf(bits: number): { word: string; level: number } {
  if (bits < 50) return { word: t('generator.strength.weak'), level: 1 }
  if (bits < 70) return { word: t('generator.strength.fair'), level: 2 }
  if (bits < 100) return { word: t('generator.strength.strong'), level: 3 }
  return { word: t('generator.strength.very'), level: 4 }
}

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, Number.isFinite(n) ? Math.round(n) : lo))

/** The generator body. `extra` builds the bottom action (Use / New login) from a getter of the current value. */
function build(ctx: Ctx, extra: ((get: () => string) => HTMLElement) | null, primaryCopy: boolean, wide = false): { root: HTMLElement; wipe(): void } {
  const { pass } = ctx
  let mode: Mode = 'random'
  const o: GenOptions = { ...DEFAULT_GEN }
  let words = 4, sep = '-', cap = true, num = false, pinLen = 6, pinNoRepeat = true
  let value = ''
  let seq = 0

  const out = h('div', { class: 'gen-out gen-value', 'aria-live': 'polite', 'aria-label': t('generator.out') })
  const show = (v: string) => out.replaceChildren(readablePassword(v))
  const note = h('div', { class: 'gen-note', hidden: true })
  const meter = h('div', { class: 'gen-meter' }, strengthMeter(0, ''))
  const err = h('div', { class: 'error', hidden: true })
  const tabs = h('div', { class: 'gen-tabs' })
  const opts = h('div', { class: 'gen-opts' })
  const setMeter = (score: 0 | 1 | 2 | 3 | 4, label: string) => meter.replaceChildren(strengthMeter(score, label))

  const make = async () => {
    const my = ++seq
    err.setAttribute('hidden', '')
    try {
      let v: string
      if (mode === 'random') v = await pass.generate(o)
      else if (mode === 'passphrase') v = await pass.generatePassphrase(words, sep, cap, num)
      else {
        v = await pass.generatePin(pinLen)
        // No repeated digits: draw again (a few tries) until all digits differ.
        for (let i = 0; pinNoRepeat && new Set(v).size < v.length && i < 200; i++) { v = await pass.generatePin(pinLen); if (my !== seq) return }
      }
      if (my !== seq) return
      // Show the value first: the strength estimate can be slow (passphrases) or fail, and must never hold the value back.
      value = v
      show(v)
      let bits: number
      try { bits = mode === 'random' ? await pass.entropy(o) : (await pass.strength(v)).bits } catch { bits = NaN }
      if (my !== seq) return
      if (!Number.isFinite(bits)) { setMeter(0, ''); return }
      const s = strengthOf(bits)
      setMeter(s.level as 1 | 2 | 3 | 4, t('generator.bits', { word: s.word, bits: Math.round(bits) }))
    } catch (e) {
      if (my !== seq) return
      value = ''; out.replaceChildren()
      err.textContent = ctx.fail(e); err.removeAttribute('hidden')
    }
  }

  const slider = (label: string, min: number, max: number, get: () => number, set: (n: number) => void, key: string) => {
    const val = h('span', { class: 'gen-val' }, String(get()))
    const r = h('input', { type: 'range', min: String(min), max: String(max), value: String(get()), 'aria-label': label, class: `gen-range gen-${key}` })
    const fill = () => r.style.setProperty('--fill', `${((Number(r.value) - min) / (max - min)) * 100}%`)
    fill()
    r.addEventListener('input', () => { const n = clamp(Number(r.value), min, max); set(n); val.textContent = String(n); fill(); void make() })
    return h('div', { class: 'gen-slider' },
      h('div', { class: 'gen-slider-top' }, h('span', {}, label), val), r,
      h('div', { class: 'gen-ends' }, h('span', {}, String(min)), h('span', {}, String(max))))
  }
  const toggle = (label: string, get: () => boolean, set: (b: boolean) => void, key: string, guard?: () => boolean, sub?: HTMLElement) => {
    const sw = toggleSwitch({ label, checked: get(), onChange: (v) => { set(v); if (guard && !guard()) { set(true); sw.checked = true } void make() } })
    sw.classList.add('switch', `gen-${key}`)
    return h('label', { class: 'gen-opt' }, sub ? h('span', { class: 'gen-lbl' }, h('span', {}, label), sub) : h('span', {}, label), sw)
  }
  const classes = (): boolean => o.lower || o.upper || o.digits || o.symbols

  const drawOpts = () => {
    opts.replaceChildren()
    if (mode === 'random') {
      opts.append(slider(t('generator.length'), 8, 40, () => o.length, (n) => { o.length = n }, 'length'),
        h('div', { class: 'gen-group gen-grid' },
          toggle(t('generator.upper'), () => o.upper, (b) => { o.upper = b }, 'upper', classes),
          toggle(t('generator.lower'), () => o.lower, (b) => { o.lower = b }, 'lower', classes),
          toggle(t('generator.digits'), () => o.digits, (b) => { o.digits = b }, 'digits', classes),
          toggle(t('generator.symbols'), () => o.symbols, (b) => { o.symbols = b }, 'symbols', classes),
          h('div', { class: 'gen-ambig' }, toggle(t('generator.ambig'), () => o.avoidAmbiguous, (b) => { o.avoidAmbiguous = b }, 'ambig',
            undefined, h('span', { class: 'gen-removed', 'aria-hidden': 'true' }, 'l 1 I O 0 o')))))
    } else if (mode === 'passphrase') {
      opts.append(slider(t('generator.words'), 3, 10, () => words, (n) => { words = n }, 'words'),
        h('div', { class: 'gen-group' },
          toggle(t('generator.capitalize'), () => cap, (b) => { cap = b }, 'cap'),
          toggle(t('generator.number'), () => num, (b) => { num = b }, 'num'),
          h('div', { class: 'gen-opt' }, h('span', {}, t('generator.separator')),
            segmented<string>({ label: t('generator.separator'), value: sep, options: [
              { value: '-', label: '-' }, { value: '.', label: '.' }, { value: ' ', label: t('generator.space') }, { value: '_', label: '_' }],
            onChange: (v) => { sep = v; void make() } }))))
    } else {
      opts.append(slider(t('generator.digitsLen'), 4, 12, () => pinLen, (n) => { pinLen = n }, 'pin'),
        h('div', { class: 'gen-group' }, toggle(t('generator.noRepeat'), () => pinNoRepeat, (b) => { pinNoRepeat = b }, 'norepeat')))
    }
  }
  const drawTabs = () => {
    tabs.replaceChildren(segmented<Mode>({ label: t('generator.mode'), value: mode, options: MODES.map((m) => ({ value: m, label: t(`generator.tab.${m}`) })),
      onChange: (m) => { mode = m; value = ''; out.replaceChildren(); drawNote(); drawOpts(); void make() } }))
  }
  const drawNote = () => { note.textContent = mode === 'pin' ? t('generator.pinNote') : ''; note.toggleAttribute('hidden', mode !== 'pin') }
  drawTabs(); drawNote(); drawOpts(); void make()

  const get = () => value
  const doCopy = () => { if (value) void copyText(pass, value, t('generator.copyLabel')) }
  const regen = iconBtn('gen', t('generator.regen'), () => void make())
  regen.classList.add('gen-regen')
  const copyIb = iconBtn('copy', t('generator.copy'), doCopy)
  copyIb.classList.add('gen-copyib')
  const root = h('div', { class: 'gen-body' + (wide ? ' gen-wide' : '') },
    tabs,
    h('div', { class: 'gen-result' },
      h('div', { class: 'gen-valrow' }, out, h('div', { class: 'gen-ibs' }, regen, copyIb)),
      meter, note, err),
    h('div', { class: 'gen-optcard' }, opts),
    ...(wide ? [h('div', { class: 'gen-actions' }, ...(extra ? [extra(get)] : []),
      h('button', { class: 'gen-copy', type: 'button', onclick: doCopy }, icon('copy', 14), t('generator.copy')))] : extra ? [extra(get)] : []))
  const wipe = () => { value = ''; seq++; out.replaceChildren() }
  return { root, wipe }
}

export function generatorPanel(ctx: Ctx): HTMLElement {
  // Full page: "Use this password" opens a new login with the password filled in.
  const can = writable(ctx)
  const g = build(ctx, can ? (get) => h('button', { class: 'primary gen-use', type: 'button', onclick: () => {
    const v = get()
    if (!v) return
    const draft = blankItem('login')
    const f = draft.fields.find((x) => x.name === 'Password')
    if (f) f.value = v
    g.wipe()
    ctx.go({ k: 'edit', type: 'login', draft })
  } }, t('generator.use')) : null, true, true)
  return h('div', { class: 'panel gen-page' }, h('h1', {}, t('generator.title')), h('p', { class: 'sub' }, t('generator.sub')),
    ...(can ? [] : [h('p', { class: 'sub', role: 'note' }, t('plan.gen'))]), g.root)
}

/** Popover for the editor: "Use this password" hands the value to `onUse`; nothing is kept afterwards. */
export function generatorPopover(ctx: Ctx, onUse: (pw: string) => void): HTMLElement {
  const g = build(ctx, (get) => h('button', { class: 'primary gen-use', type: 'button', onclick: () => {
    const v = get()
    if (!v) return
    g.wipe()
    onUse(v)
  } }, t('generator.use')), false)
  const pop = h('div', { class: 'gen-pop gen-card', role: 'dialog', 'aria-label': t('generator.popTitle'), tabindex: '-1' }, h('h2', {}, t('generator.popTitle')), g.root)
  // The editor owns open/close (its Generate button toggles it). Escape clicks that button, then puts focus back on the fresh one.
  pop.addEventListener('keydown', (ev) => {
    if (ev.key !== 'Escape') return
    ev.preventDefault(); ev.stopPropagation()
    const field = pop.closest('.ed-field')
    const btn = field?.querySelector<HTMLButtonElement>('button.gen[aria-expanded="true"]')
    const id = field?.getAttribute('data-id')
    btn?.click()
    queueMicrotask(() => {
      const sel = id ? `.ed-field[data-id="${CSS.escape(id)}"] button.gen` : null
      ;(sel ? document.querySelector<HTMLButtonElement>(sel) : null)?.focus()
    })
  })
  queueMicrotask(() => requestAnimationFrame(() => {
    if (!pop.isConnected) return
    pop.focus()
    pop.scrollIntoView({ block: 'nearest' })
  }))
  return pop
}
