// Forgot password (PM-A45..A50): options, honest dead end, master key, wrong words, new password, done.
// The master key words and the new key material only ever go to PassApi (wasm).
import type { PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { h, icon } from './dom.ts'
import { authShell } from './authshell.ts'
import { field, callout, strengthMeter } from './ui.ts'
import { linkScreen } from './link.ts'
import { offerAfterSignIn } from './lockscreen.ts'
import { t } from '../i18n.ts'

const raw = (e: unknown): string => {
  const m = (e as Error)?.message ?? String(e)
  return `${m} ${errMessage(m)}`.toLowerCase()
}

export function recoverScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, done: () => Promise<void>): void {
  const draw = (main: Node[], back?: { label: string; onClick: () => void }) => root.replaceChildren(authShell(main, { back }))
  const eyeFor = (inputs: HTMLInputElement[]) => {
    const eye = h('button', { class: 'ib act', type: 'button', 'aria-label': t('signup.pw.show'), onclick: () => {
      const shown = inputs[0]!.getAttribute('type') === 'text'
      for (const i of inputs) i.setAttribute('type', shown ? 'password' : 'text')
      eye.setAttribute('aria-label', t(shown ? 'signup.pw.show' : 'signup.pw.hide'))
      eye.replaceChildren(icon(shown ? 'eye' : 'eye-off', 16))
    } }, icon('eye', 16))
    return eye
  }
  const form = (onSubmit: () => void, ...kids: (Node | string)[]) => {
    const f = h('form', { class: 'auth-form', novalidate: true }, ...kids)
    f.addEventListener('submit', (ev) => { ev.preventDefault(); onSubmit() })
    return f
  }
  const card = (ic: string, title: string, sub: string, btn: HTMLButtonElement) =>
    h('div', { class: 'rc-card' }, h('div', { class: 'rc-head' }, h('span', { class: 'tile' }, icon(ic, 16)), h('div', { class: 'rc-t' }, h('b', {}, title), h('span', {}, sub))), btn)
  const wide = (cls: string, label: string, on: () => void) => h('button', { class: cls + ' wide', type: 'button', onclick: on }, label)

  const stepOptions = () => {
    draw([h('h1', {}, t('recover.title')), h('p', { class: 'sub' }, t('recover.options.sub')),
      h('div', { class: 'rc-opts' },
        card('key', t('recover.opt.phrase'), t('recover.opt.phrase.sub'), wide('primary', t('recover.opt.phrase.go'), () => stepPhrase())),
        card('vault', t('recover.opt.device'), t('recover.opt.device.sub'), wide('', t('recover.opt.device.go'), () => linkScreen(root, pass, opts, done, true))),
        card('lock', t('recover.opt.neither'), t('recover.opt.neither.sub'), wide('', t('recover.opt.neither.go'), stepDead)))],
    { label: t('recover.signin'), onClick: () => void done() })
  }

  const stepDead = () => {
    draw([h('h1', { class: 'rc-oneline' }, t('recover.dead.title')),
      callout({ tone: 'info', icon: 'shield', title: t('recover.dead.card'), body: t('recover.dead.card.body') }),
      h('p', { class: 'sub' }, t('recover.dead.p1')), h('h2', {}, t('recover.dead.h2')), h('p', { class: 'sub' }, t('recover.dead.p2')),
      h('a', { class: 'rc-mail', href: 'mailto:' + t('recover.support') }, icon('mail', 14), t('recover.support')),
      h('p', { class: 'su-note' }, t('recover.dead.note'))],
    { label: t('recover.back.options'), onClick: stepOptions })
  }

  let accountEmail = ''
  const stepPhrase = (email = '', words: string[] = [], wrong = false) => {
    const em = h('input', { type: 'email', autocomplete: 'username', value: email, required: true })
    const boxes = Array.from({ length: 12 }, (_, i) =>
      h('input', { type: 'text', autocomplete: 'off', autocapitalize: 'none', spellcheck: 'false', 'aria-label': `${t('recover.phrase')} ${i + 1}`, value: words[i] ?? '' }))
    const go = h('button', { class: 'primary wide', type: 'submit', disabled: true }, icon('key', 16), t('recover.phrase.go'))
    const sync = () => { go.toggleAttribute('disabled', !boxes.every((b) => b.value.trim())) }
    const fill = (ws: string[]) => { boxes.forEach((b, i) => { b.value = ws[i] ?? '' }); sync(); boxes[Math.min(ws.length, 11)]!.focus() }
    for (const b of boxes) {
      b.addEventListener('input', sync)
      b.addEventListener('paste', (ev) => {
        const ws = (ev.clipboardData?.getData('text') ?? '').toLowerCase().split(/[^a-z]+/).filter(Boolean)
        if (ws.length < 2) return
        ev.preventDefault()
        fill(ws.slice(0, 12))
      })
    }
    if (wrong) for (const b of boxes) b.setAttribute('aria-invalid', 'true')
    sync()
    const emailField = field({ label: t('recover.email'), icon: 'mail', input: em })
    const run = async () => {
      if (go.hasAttribute('disabled')) return
      const ws = boxes.map((b) => b.value.trim().toLowerCase())
      const e = em.value.trim()
      go.setAttribute('disabled', '')
      try { await pass.recoverStart(e, ws.join(' ')); accountEmail = e; stepPassword() } catch { stepPhrase(e, ws, true) }
    }
    draw([h('h1', {}, t('recover.phrase.title')), h('p', { class: 'sub' }, t('recover.phrase.sub')),
      form(run,
        ...(wrong ? [callout({ tone: 'bad', icon: 'info', title: t('recover.phrase.wrong'), body: t('recover.phrase.wrong.body') })] : []),
        emailField.el,
        h('div', { class: 'auth-words' }, ...boxes.map((b, i) => h('label', { class: 'auth-word' }, h('span', {}, String(i + 1)), b))),
        go,
        h('button', { class: 'link', type: 'button', onclick: stepDead }, t('recover.phrase.none')))],
    { label: t('recover.back.options'), onClick: stepOptions })
    ;(wrong ? boxes[0]! : em).focus()
  }

  const stepPassword = () => {
    const pw = h('input', { type: 'password', autocomplete: 'new-password', required: true })
    const pw2 = h('input', { type: 'password', autocomplete: 'new-password', required: true })
    const meter = h('div', { class: 'rc-meter', role: 'status' })
    const pwField = field({ label: t('recover.pw.label'), icon: 'lock', input: pw, actions: [eyeFor([pw, pw2])] })
    const pw2Field = field({ label: t('recover.pw.confirm'), icon: 'lock', input: pw2 })
    let seq = 0
    pw.addEventListener('input', async () => {
      const mine = ++seq
      if (!pw.value) { meter.replaceChildren(); return }
      const s = await pass.strength(pw.value).catch(() => undefined)
      if (!s || mine !== seq) return
      const score = Math.max(0, Math.min(4, Math.round(s.score))) as 0 | 1 | 2 | 3 | 4
      meter.replaceChildren(strengthMeter(score, t('signup.pw.strength.' + score)))
    })
    const go = h('button', { class: 'primary wide', type: 'submit' }, t('recover.pw.go'))
    const run = async () => {
      pwField.setError(); pw2Field.setError()
      if (pw.value !== pw2.value) return pw2Field.setError(t('recover.pw.mismatch'))
      go.setAttribute('disabled', '')
      try { const warn = await pass.recoverFinish(pw.value); stepDone(warn) } catch (x) {
        const r = raw(x)
        pwField.setError(/breach/.test(r) ? t('recover.pw.breached') : /short|min_?len/.test(r) ? t('recover.pw.short') : errMessage((x as Error).message) || t('recover.error'))
        go.removeAttribute('disabled')
      }
    }
    draw([h('h1', {}, t('recover.pw.title')), h('p', { class: 'sub' }, t('recover.pw.sub')),
      form(run, h('input', { type: 'text', name: 'username', autocomplete: 'username', value: accountEmail, readonly: true, tabindex: '-1', 'aria-hidden': 'true', class: 'pw-username' }), pwField.el, meter, pw2Field.el, go)])
    pw.focus()
  }

  const stepDone = (warn?: string) => {
    const open = async () => { await done(); await offerAfterSignIn(pass) }
    draw([h('span', { class: 'locktile' }, icon('lock', 34)), h('h1', {}, t('recover.done.title')), h('p', { class: 'sub' }, t('recover.done.sub')),
      ...(warn ? [callout({ tone: 'warn', icon: 'info', body: warn })] : []),
      h('button', { class: 'primary wide', type: 'button', onclick: () => void open() }, t('recover.done.open'))])
  }

  stepOptions()
}
