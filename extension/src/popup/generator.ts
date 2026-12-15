import { DEFAULT_GEN } from '../../../ui/src/pass.ts'
import type { GenOptions } from '../../../ui/src/pass.ts'
import type { PopupView } from '../popup-state.ts'
import { pass, h, icon, iconBtn, show, toast, track, st, lockBtn } from './common.ts'
import { go } from './router.ts'

type GenMode = 'password' | 'passphrase' | 'pin'
export function generatorScreen(back: () => void) {
  st.onEsc = back
  track('generator')
  let mode: GenMode = 'password'
  const o: GenOptions = { ...DEFAULT_GEN }
  let words = 5, pinLen = 6, value = ''
  const out = h('div', { class: 'v big gen-out', 'aria-live': 'polite' })
  const err = h('div', { class: 'error', hidden: '' })
  const opts = h('div', { class: 'opts' })
  const make = async () => {
    err.setAttribute('hidden', '')
    try {
      value = mode === 'password' ? await pass.generate(o) : mode === 'passphrase' ? await pass.generatePassphrase(words, '-', true, true) : await pass.generatePin(pinLen)
      out.textContent = value
    } catch (e) { err.textContent = (e as Error).message; err.removeAttribute('hidden') }
  }
  const range = (label: string, min: number, max: number, v: number, on: (n: number) => void) => {
    const i = h('input', { type: 'range', min: String(min), max: String(max), value: String(v), 'aria-label': label })
    const n = h('span', {}, String(v))
    i.addEventListener('input', () => { on(Number(i.value)); n.textContent = i.value; void make() })
    return h('label', { class: 'range' }, h('span', {}, label + ' ', n), i)
  }
  const box = (key: 'lower' | 'upper' | 'digits' | 'symbols', text: string) => {
    const c = h('input', { type: 'checkbox' }); c.checked = o[key]
    c.addEventListener('change', () => { o[key] = c.checked; if (!(o.lower || o.upper || o.digits || o.symbols)) { o[key] = true; c.checked = true } void make() })
    return h('label', { class: 'ed-hide' }, c, text)
  }
  const tabs = h('div', { class: 'chips' })
  const draw = () => {
    tabs.replaceChildren(...(['password', 'passphrase', 'pin'] as GenMode[]).map((m) =>
      h('button', { class: 'chip' + (mode === m ? ' on' : ''), type: 'button', onclick: () => { mode = m; draw(); void make() } }, m === 'pin' ? 'PIN' : m[0]!.toUpperCase() + m.slice(1))))
    opts.replaceChildren(...(mode === 'password'
      ? [range('Length', 8, 40, o.length, (n) => { o.length = n }), h('div', { class: 'opts' }, box('lower', 'a-z'), box('upper', 'A-Z'), box('digits', '0-9'), box('symbols', '!@#'))]
      : mode === 'passphrase' ? [range('Words', 3, 10, words, (n) => { words = n })] : [range('Digits', 4, 12, pinLen, (n) => { pinLen = n })]))
  }
  show(h('div', { class: 'bar' }, h('button', { class: 'link back', onclick: back }, icon('back', 14), 'Back'), lockBtn()),
    h('h1', {}, 'Generator'), h('p', { class: 'sub' }, 'Made on this device. Nothing is sent anywhere.'), tabs,
    h('div', { class: 'box gen' }, out, h('div', { class: 'actions' }, iconBtn('gen', 'New', () => void make()),
      iconBtn('copy', 'Copy', () => { if (value) void navigator.clipboard.writeText(value).then(() => pass.touch()).then(() => toast('Copied')) }))),
    err, opts)
  draw()
  void make()
}


export async function screen(_root: HTMLElement, v: PopupView): Promise<void> {
  generatorScreen(() => void go({ ...v, screen: 'list', itemId: undefined }))
}
