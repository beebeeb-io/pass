import { DEFAULT_GEN } from '../pass.ts'
import type { GenOptions } from '../pass.ts'
import { blankItem } from '../edit.ts'
import { t } from '../i18n.ts'
import { copyText } from './clipboard.ts'
import type { Ctx } from './ctx.ts'
import { h, icon, iconBtn } from './dom.ts'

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
function build(ctx: Ctx, extra: (get: () => string) => HTMLElement): { root: HTMLElement; wipe(): void } {
  const { pass } = ctx
  let mode: Mode = 'random'
  const o: GenOptions = { ...DEFAULT_GEN }
  let words = 4, sep = '-', cap = true, num = false, pinLen = 6
  let value = ''
  let seq = 0

  const out = h('div', { class: 'v big gen-out gen-value', 'aria-live': 'polite' })
  const meter = h('div', { class: 'gen-meter s0' }, h('span', { class: 'seg' }), h('span', { class: 'seg' }), h('span', { class: 'seg' }), h('span', { class: 'seg' }))
  const meterText = h('p', { class: 'sub gen-strength' })
  const err = h('div', { class: 'error', hidden: true })
  const tabs = h('div', { class: 'gen-tabs', role: 'tablist' })
  const opts = h('div', { class: 'gen-opts' })

  const make = async () => {
    const my = ++seq
    err.setAttribute('hidden', '')
    try {
      let v: string
      if (mode === 'random') v = await pass.generate(o)
      else v = mode === 'passphrase' ? await pass.generatePassphrase(words, sep, cap, num) : await pass.generatePin(pinLen)
      if (my !== seq) return
      // Show the value first: the strength estimate can be slow (passphrases) or fail, and must never hold the value back.
      value = v
      out.textContent = v
      let bits: number
      try { bits = mode === 'random' ? await pass.entropy(o) : (await pass.strength(v)).bits } catch { bits = NaN }
      if (my !== seq) return
      if (!Number.isFinite(bits)) { meter.className = 'gen-meter s0'; meterText.textContent = ''; return }
      const s = strengthOf(bits)
      meter.className = `gen-meter s${s.level}`
      meterText.textContent = t('generator.bits', { word: s.word, bits: Math.round(bits) })
    } catch (e) {
      if (my !== seq) return
      value = ''; out.textContent = ''
      err.textContent = ctx.fail(e); err.removeAttribute('hidden')
    }
  }

  const slider = (label: string, min: number, max: number, get: () => number, set: (n: number) => void, key: string) => {
    const val = h('span', { class: 'gen-val' }, String(get()))
    const r = h('input', { type: 'range', min: String(min), max: String(max), value: String(get()), 'aria-label': label, class: `gen-${key}` })
    r.addEventListener('input', () => { const n = clamp(Number(r.value), min, max); set(n); val.textContent = String(n); void make() })
    return h('label', { class: 'gen-row range' }, h('span', {}, label, ' ', val), r)
  }
  const check = (label: string, get: () => boolean, set: (b: boolean) => void, key: string, guard?: () => boolean) => {
    const c = h('input', { type: 'checkbox', class: `gen-${key}` }); c.checked = get()
    c.addEventListener('change', () => { set(c.checked); if (guard && !guard()) { set(true); c.checked = true } void make() })
    return h('label', { class: 'ed-hide gen-check' }, c, label)
  }
  const classes = (): boolean => o.lower || o.upper || o.digits || o.symbols

  const drawOpts = () => {
    opts.replaceChildren()
    if (mode === 'random') {
      opts.append(slider(t('generator.length'), 8, 40, () => o.length, (n) => { o.length = n }, 'length'),
        h('div', { class: 'opts' },
          check(t('generator.upper'), () => o.upper, (b) => { o.upper = b }, 'upper', classes),
          check(t('generator.lower'), () => o.lower, (b) => { o.lower = b }, 'lower', classes),
          check(t('generator.digits'), () => o.digits, (b) => { o.digits = b }, 'digits', classes),
          check(t('generator.symbols'), () => o.symbols, (b) => { o.symbols = b }, 'symbols', classes)))
    } else if (mode === 'passphrase') {
      const s = h('input', { type: 'text', maxlength: '1', value: sep, 'aria-label': t('generator.separator'), class: 'gen-sep' })
      s.addEventListener('input', () => { sep = s.value.slice(0, 1); void make() })
      opts.append(slider(t('generator.words'), 3, 12, () => words, (n) => { words = n }, 'words'),
        h('label', { class: 'gen-row' }, h('span', {}, t('generator.separator')), s),
        h('div', { class: 'opts' },
          check(t('generator.capitalize'), () => cap, (b) => { cap = b }, 'cap'),
          check(t('generator.number'), () => num, (b) => { num = b }, 'num')))
    } else {
      opts.append(slider(t('generator.length'), 4, 12, () => pinLen, (n) => { pinLen = n }, 'pin'))
    }
  }
  const drawTabs = () => {
    tabs.replaceChildren(...MODES.map((m) => h('button', {
      class: 'chip gen-tab' + (m === mode ? ' on' : ''), type: 'button', role: 'tab', 'aria-selected': m === mode ? 'true' : 'false', 'data-mode': m,
      onclick: () => { mode = m; value = ''; out.textContent = ''; drawTabs(); drawOpts(); void make() },
    }, t(`generator.tab.${m}`))))
  }
  drawTabs(); drawOpts(); void make()

  const get = () => value
  const root = h('div', { class: 'gen-body' },
    h('div', { class: 'box gen' }, out,
      h('div', { class: 'actions' }, iconBtn('copy', t('generator.copy'), () => { if (value) void copyText(pass, value, t('generator.copyLabel')) }))),
    meter, meterText, err, tabs, opts,
    h('div', { class: 'gen-actions' },
      h('button', { class: 'ghost gen-regen', type: 'button', onclick: () => void make() }, icon('gen', 14), t('generator.regen')),
      h('button', { class: 'ghost gen-copy', type: 'button', onclick: () => { if (value) void copyText(pass, value, t('generator.copyLabel')) } }, icon('copy', 14), t('generator.copy'))),
    extra(get))
  const wipe = () => { value = ''; seq++; out.textContent = '' }
  return { root, wipe }
}

export function generatorPanel(ctx: Ctx): HTMLElement {
  const g = build(ctx, (get) => h('button', { class: 'edit gen-newlogin', type: 'button', onclick: () => {
    const draft = blankItem('login')
    const f = draft.fields.find((x) => x.name === 'Password')
    if (f) f.value = get()
    g.wipe()
    ctx.go({ k: 'edit', type: 'login', draft })
  } }, t('generator.newLogin')))
  return h('div', { class: 'panel' }, h('h1', {}, t('generator.title')), h('p', { class: 'sub' }, t('generator.sub')), g.root)
}

/** Popover for the editor: "Use this password" hands the value to `onUse`; nothing is kept afterwards. */
export function generatorPopover(ctx: Ctx, onUse: (pw: string) => void): HTMLElement {
  const g = build(ctx, (get) => h('button', { class: 'edit gen-use', type: 'button', onclick: () => {
    const v = get()
    if (!v) return
    g.wipe()
    onUse(v)
  } }, t('generator.use')))
  return h('div', { class: 'gen-pop', role: 'dialog', 'aria-label': t('generator.popTitle') }, h('h2', {}, t('generator.popTitle')), g.root)
}
