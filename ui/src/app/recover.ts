// Forgot password (PM-A45..A50): options, honest dead end, recovery phrase, wrong phrase, new password, done.
// The phrase and the new key material only ever go to PassApi (wasm).
import type { PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { h, icon, lockup } from './dom.ts'
import { linkScreen } from './link.ts'
import { t } from '../i18n.ts'

const raw = (e: unknown): string => {
  const m = (e as Error)?.message ?? String(e)
  return `${m} ${errMessage(m)}`.toLowerCase()
}

export function recoverScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, done: () => Promise<void>): void {
  const draw = (...kids: (Node | string)[]) => root.replaceChildren(h('div', { class: 'auth recover' }, ...kids))
  const back = (to: () => void, label = t('recover.back')) => h('button', { class: 'link su-back', type: 'button', onclick: to }, icon('back', 14), label)
  const err = () => h('div', { class: 'error', role: 'alert', hidden: true })
  const show = (el: HTMLElement, msg: string) => { el.textContent = msg; el.removeAttribute('hidden') }
  const form = (onSubmit: () => void, ...kids: (Node | string)[]) => {
    const f = h('form', { class: 'auth-form', novalidate: true }, ...kids)
    f.addEventListener('submit', (ev) => { ev.preventDefault(); onSubmit() })
    return f
  }
  const option = (ic: string, title: string, sub: string, on: () => void) =>
    h('button', { class: 'rc-opt', type: 'button', onclick: on }, icon(ic, 20), h('span', { class: 'rc-t' }, h('b', {}, title), h('span', {}, sub)), icon('back', 14))

  const stepOptions = () => {
    draw(lockup(), h('h1', {}, t('recover.title')), h('p', { class: 'sub' }, t('recover.options.sub')),
      h('div', { class: 'rc-opts' },
        option('key', t('recover.opt.phrase'), t('recover.opt.phrase.sub'), () => stepPhrase()),
        option('vault', t('recover.opt.device'), t('recover.opt.device.sub'), () => linkScreen(root, pass, opts, done)),
        option('lock', t('recover.opt.neither'), t('recover.opt.neither.sub'), stepDead)),
      h('button', { class: 'link', type: 'button', onclick: () => void done() }, t('recover.signin')))
  }

  const stepDead = () => {
    draw(back(stepOptions, t('recover.title')), h('h1', {}, t('recover.dead.title')),
      h('div', { class: 'rc-card', role: 'note' }, icon('lock', 18), h('div', {}, h('b', {}, t('recover.dead.card')), h('p', {}, t('recover.dead.card.body')))),
      h('p', { class: 'sub' }, t('recover.dead.p1')), h('h2', {}, t('recover.dead.h2')), h('p', { class: 'sub' }, t('recover.dead.p2')),
      h('a', { class: 'rc-mail', href: 'mailto:' + t('recover.support') }, t('recover.support')),
      h('p', { class: 'su-note' }, t('recover.dead.note')),
      h('button', { class: 'rc-secondary', type: 'button', onclick: stepOptions }, t('recover.dead.back')))
  }

  const stepPhrase = (email = '', phrase = '', wrong = false) => {
    const em = h('input', { type: 'email', autocomplete: 'username', value: email, required: true })
    const ph = h('textarea', { rows: '3', autocomplete: 'off', autocapitalize: 'none', spellcheck: 'false', required: true }, phrase)
    const out = err()
    if (wrong) show(out, t('recover.phrase.wrong'))
    const go = h('button', { class: 'primary', type: 'submit' }, t('recover.phrase.go'))
    const run = async () => {
      const words = (ph as HTMLTextAreaElement).value.trim().split(/\s+/).filter(Boolean)
      const e = (em as HTMLInputElement).value.trim()
      if (words.length !== 12) return show(out, t('recover.phrase.count'))
      go.setAttribute('disabled', '')
      out.setAttribute('hidden', '')
      try { await pass.recoverStart(e, words.join(' ')); stepPassword() } catch (x) {
        stepPhrase(e, words.join(' '), true)
        void x
      }
    }
    draw(back(stepOptions), h('h1', {}, t('recover.phrase.title')), h('p', { class: 'sub' }, t('recover.phrase.sub')),
      form(run, h('label', {}, t('recover.email'), em), h('label', {}, t('recover.phrase'), ph), h('p', { class: 'su-note' }, t('recover.phrase.hint')), out, go))
    ;(wrong ? ph : em).focus()
  }

  const stepPassword = () => {
    const pw = h('input', { type: 'password', autocomplete: 'new-password', required: true })
    const pw2 = h('input', { type: 'password', autocomplete: 'new-password', required: true })
    const out = err()
    const go = h('button', { class: 'primary', type: 'submit' }, t('recover.pw.go'))
    const run = async () => {
      out.setAttribute('hidden', '')
      if (pw.value !== pw2.value) return show(out, t('recover.pw.mismatch'))
      go.setAttribute('disabled', '')
      try { await pass.recoverFinish(pw.value); stepDone() } catch (x) {
        const r = raw(x)
        show(out, /breach/.test(r) ? t('recover.pw.breached') : /short|min_?len/.test(r) ? t('recover.pw.short') : errMessage((x as Error).message) || t('recover.error'))
        go.removeAttribute('disabled')
      }
    }
    draw(lockup(), h('h1', {}, t('recover.pw.title')), h('p', { class: 'sub' }, t('recover.pw.sub')),
      form(run, h('label', {}, t('recover.pw.label'), pw), h('label', {}, t('recover.pw.confirm'), pw2), out, go))
    pw.focus()
  }

  const stepDone = () => {
    draw(lockup(), h('span', { class: 'locktile' }, icon('lock', 34)), h('h1', {}, t('recover.done.title')), h('p', { class: 'sub' }, t('recover.done.sub')),
      h('button', { class: 'primary', type: 'button', onclick: () => void done() }, t('recover.done.open')))
  }

  stepOptions()
}
