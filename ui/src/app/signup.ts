// Create an account (PM-A31..A44): email, code, terms, password, phrase (shown once) + three-word check, device name, done.
// Every key and account step goes through PassApi (wasm); the screen only collects text.
import type { PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import { ConfirmPositions } from '../pass/signup.ts'
import type { AppOptions } from './ctx.ts'
import { copyText } from './clipboard.ts'
import { h, icon, lockup } from './dom.ts'
import { authShell } from './authshell.ts'
import { field } from './ui.ts'
import { t } from '../i18n.ts'

type Step = 'email' | 'verify' | 'terms' | 'password' | 'phrase' | 'confirm' | 'device' | 'creating' | 'done'
const NAMES: Record<string, string> = { email: 'email', verify: 'verify', terms: 'terms', password: 'password', phrase: 'phrase', confirm: 'confirm', device: 'device' }
const NUM: Record<string, number> = { email: 1, verify: 2, terms: 3, password: 4, phrase: 5, confirm: 5, device: 6 }
const TERMS_URL = 'https://beebeeb.io/terms'
const PRIVACY_URL = 'https://beebeeb.io/privacy'

const raw = (e: unknown): string => {
  const m = (e as Error)?.message ?? String(e)
  return `${m} ${errMessage(m)}`.toLowerCase()
}

export function signupScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, done: () => Promise<void>): void {
  void opts
  let email = ''
  let codeLength = 0 // from core's policy, set by signUpStart
  let phrase: string[] = []
  type Back = { label: string; onClick: () => void }
  const draw = (backTo: Back | undefined, ...kids: (Node | string)[]) =>
    root.replaceChildren(h('div', { class: 'signup' }, authShell(kids.map((k) => (typeof k === 'string' ? document.createTextNode(k) : k)), backTo ? { back: backTo } : {})))
  const bar = (step: Step) => {
    const n = NUM[step] ?? 0
    const label = t('signup.step', { n, name: t('signup.name.' + NAMES[step]) })
    return h('div', { class: 'su-progress' },
      h('div', { class: 'su-segs', 'aria-hidden': 'true' }, ...[1, 2, 3, 4, 5, 6].map((i) => h('span', { class: 'seg' + (i <= n ? ' on' : '') }))),
      h('span', { class: 'su-n' }, label))
  }
  type Out = { setError(msg?: string): void }
  const show = (o: Out, msg: string) => o.setError(msg)
  const back = (onClick: () => void, label = t('signup.back')): Back => ({ label, onClick })
  const txt = (o: { label?: string; icon?: string; input: HTMLInputElement; hint?: string; actions?: HTMLElement[] }) => field(o)
  const head = (step: Step, title: string, sub: string) => [bar(step), h('h1', {}, title), h('p', { class: 'sub' }, sub)]
  /** Runs `fn` with the submit button disabled; failures go to `out`. */
  const guard = (btn: HTMLElement, out: Out, fn: () => Promise<void>, map?: (e: unknown) => string) => async () => {
    btn.setAttribute('disabled', '')
    out.setError()
    try { await fn() } catch (e) {
      show(out, map?.(e) ?? (errMessage((e as Error).message) || t('signup.error')))
      btn.removeAttribute('disabled')
    }
  }
  const form = (onSubmit: () => void, ...kids: (Node | string)[]) => {
    const f = h('form', { class: 'auth-form', novalidate: true }, ...kids)
    f.addEventListener('submit', (ev) => { ev.preventDefault(); onSubmit() })
    return f
  }

  const stepEmail = () => {
    const em = h('input', { type: 'email', autocomplete: 'email', value: email, required: true })
    const out = txt({ label: t('signup.email.label'), icon: 'mail', input: em, hint: t('signup.email.hint', { n: codeLength || 8 }) })
    const go = h('button', { class: 'primary', type: 'submit' }, t('signup.email.go'))
    const run = guard(go, out, async () => {
      const v = em.value.trim()
      if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(v)) throw new Error(t('signup.email.invalid'))
      codeLength = await pass.signUpStart(v)
      email = v
      stepVerify()
    }, (e) => (e as Error).message === t('signup.email.invalid') ? t('signup.email.invalid') : errMessage((e as Error).message) || t('signup.error'))
    draw(back(() => void done(), t('signup.welcome')), bar('email'), h('h1', {}, t('signup.title')), h('p', { class: 'sub' }, t('signup.email.sub')),
      form(run, out.el, go),
      h('button', { class: 'link', type: 'button', onclick: () => void done() }, t('signup.signin')))
    em.focus()
  }

  const stepVerify = (notice = '') => {
    const code = h('input', { type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code', maxlength: String(codeLength), required: true })
    const out = txt({ label: t('signup.verify.label'), input: code })
    const info = h('div', { class: 'note', role: 'status', hidden: !notice }, notice)
    const go = h('button', { class: 'primary', type: 'submit' }, t('signup.verify.go'))
    const run = guard(go, out, async () => { await pass.signUpVerifyEmail(code.value); stepTerms() },
      (e) => /wrong_code/.test(raw(e)) ? t('signup.verify.wrong') : errMessage((e as Error).message) || t('signup.error'))
    draw(back(stepEmail), ...head('verify', t('signup.verify.title'), t('signup.verify.sub', { n: codeLength, email })),
      form(run, out.el, info, go),
      h('button', { class: 'link', type: 'button', onclick: async () => {
        try { codeLength = await pass.signUpStart(email); stepVerify(t('signup.verify.resent')) } catch (e) { show(out, errMessage((e as Error).message) || t('signup.error')) }
      } }, t('signup.verify.resend')))
    code.focus()
  }

  const stepTerms = () => {
    const agree = h('input', { type: 'checkbox', id: 'su-agree' })
    const out = txt({ input: h('input', { type: 'hidden' }) })
    const go = h('button', { class: 'primary', type: 'submit', disabled: true }, t('signup.continue'))
    agree.addEventListener('change', () => (agree as HTMLInputElement).checked ? go.removeAttribute('disabled') : go.setAttribute('disabled', ''))
    const run = guard(go, out, async () => { await pass.signUpAcceptTerms(); stepPassword() })
    const link = (href: string, text: string) => h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, text)
    draw(back(() => stepVerify()), ...head('terms', t('signup.terms.title'), t('signup.terms.sub')),
      form(run,
        h('p', { class: 'su-links' }, link(TERMS_URL, t('signup.terms.tos')), ' · ', link(PRIVACY_URL, t('signup.terms.privacy'))),
        h('label', { class: 'su-check', for: 'su-agree' }, agree, t('signup.terms.agree')), out.el, go))
  }

  const stepPassword = () => {
    const pw = h('input', { type: 'password', autocomplete: 'new-password', required: true })
    const pw2 = h('input', { type: 'password', autocomplete: 'new-password', required: true })
    const out = txt({ label: t('signup.pw.confirm'), input: pw2 })
    const meter = h('div', { class: 'su-meter', 'aria-hidden': 'true' }, ...[1, 2, 3, 4].map(() => h('span', { class: 'seg' })))
    const label = h('span', { class: 'su-strength', role: 'status' })
    const eye = h('button', { class: 'ib', type: 'button', title: t('signup.pw.show'), 'aria-label': t('signup.pw.show'), onclick: () => {
      const shown = pw.getAttribute('type') === 'text'
      pw.setAttribute('type', shown ? 'password' : 'text')
      pw2.setAttribute('type', shown ? 'password' : 'text')
      eye.setAttribute('aria-label', t(shown ? 'signup.pw.show' : 'signup.pw.hide'))
      eye.replaceChildren(icon(shown ? 'eye' : 'eye-off'))
    } }, icon('eye'))
    let seq = 0
    pw.addEventListener('input', async () => {
      const mine = ++seq
      if (!pw.value) { meter.className = 'su-meter'; label.textContent = ''; return }
      const s = await pass.strength(pw.value).catch(() => undefined)
      if (!s || mine !== seq) return
      const score = Math.max(0, Math.min(4, Math.round(s.score)))
      meter.className = 'su-meter s' + score
      label.textContent = t('signup.pw.strength.' + score)
    })
    const go = h('button', { class: 'primary', type: 'submit' }, t('signup.continue'))
    const run = guard(go, out, async () => {
      if (pw.value !== pw2.value) throw new Error(t('signup.pw.mismatch'))
      await pass.signUpSetPassword(pw.value)
      await stepPhrase()
    }, (e) => {
      const r = raw(e)
      if (r.includes(t('signup.pw.mismatch').toLowerCase())) return t('signup.pw.mismatch')
      if (/breach/.test(r)) return t('signup.pw.breached')
      if (/short|min_?len|too_?short/.test(r)) return t('signup.pw.short')
      if (/weak/.test(r)) return t('signup.pw.weak')
      return errMessage((e as Error).message) || t('signup.error')
    })
    draw(back(stepTerms), ...head('password', t('signup.pw.title'), t('signup.pw.sub')),
      form(run, txt({ label: t('signup.pw.label'), input: pw, actions: [eye] }).el, h('div', { class: 'su-meterrow' }, meter, label),
        out.el, h('p', { class: 'su-note' }, t('signup.pw.note')), go))
    pw.focus()
  }

  const stepPhrase = async () => {
    phrase = await pass.signUpPhrase()
    const wrote = h('input', { type: 'checkbox', id: 'su-wrote' })
    const go = h('button', { class: 'primary', type: 'button', disabled: true, onclick: () => void stepConfirm() }, t('signup.phrase.go'))
    wrote.addEventListener('change', () => (wrote as HTMLInputElement).checked ? go.removeAttribute('disabled') : go.setAttribute('disabled', ''))
    draw(back(() => void stepPassword()), ...head('phrase', t('signup.phrase.title'), t('signup.phrase.sub')),
      h('ol', { class: 'su-words' }, ...phrase.map((w, i) => h('li', {}, h('span', { class: 'n' }, String(i + 1)), h('span', { class: 'w' }, w)))),
      h('div', { class: 'su-warn', role: 'note' }, icon('lock', 18), h('div', {}, h('b', {}, t('signup.phrase.warn.title')), h('p', {}, t('signup.phrase.warn.body')))),
      h('button', { type: 'button', class: 'su-copy', onclick: () => void copyText(pass, phrase.join(' '), t('signup.phrase.copied')) }, icon('copy', 15), t('signup.phrase.copy')),
      h('label', { class: 'su-check', for: 'su-wrote' }, wrote, t('signup.phrase.wrote')), go)
  }

  const stepConfirm = async (positions?: number[]) => {
    if (!positions) {
      try { await pass.signUpConfirmWords({}); return } catch (e) {
        if (!(e instanceof ConfirmPositions)) throw e
        positions = e.positions
      }
    }
    const asked = positions
    const inputs = asked.map((p) => h('input', { type: 'text', autocomplete: 'off', autocapitalize: 'none', spellcheck: 'false', required: true }))
    const out = txt({ input: h('input', { type: 'hidden' }) })
    const go = h('button', { class: 'primary', type: 'submit' }, t('signup.confirm.go'))
    const run = guard(go, out, async () => {
      const words: Record<number, string> = {}
      asked.forEach((p, i) => { words[p] = inputs[i]!.value })
      await pass.signUpConfirmWords(words)
      stepDevice()
    }, (e) => /wrong|words|match/.test(raw(e)) ? t('signup.confirm.wrong') : errMessage((e as Error).message) || t('signup.error'))
    draw(back(() => void stepPhrase()), ...head('confirm', t('signup.confirm.title'), t('signup.confirm.sub')),
      form(run, ...asked.map((p, i) => txt({ label: t('signup.confirm.word', { n: p }), input: inputs[i]! }).el), out.el, go),
      h('button', { class: 'link', type: 'button', onclick: () => void stepPhrase() }, t('signup.confirm.show')))
    inputs[0]?.focus()
  }

  const stepDevice = () => {
    const name = h('input', { type: 'text', autocomplete: 'off', maxlength: '64', value: t('signup.device.default'), required: true })
    const out = txt({ label: t('signup.device.label'), input: name })
    const go = h('button', { class: 'primary', type: 'submit' }, t('signup.device.create'))
    const run = async () => {
      const n = name.value.trim()
      if (!n) return
      go.setAttribute('disabled', '')
      out.setError()
      draw(undefined, lockup(), h('div', { class: 'su-spin', role: 'status', 'aria-label': t('signup.creating.title') }), h('h1', {}, t('signup.creating.title')), h('p', { class: 'sub' }, t('signup.creating.sub')))
      try { await pass.signUpFinish(n); stepDone() } catch (e) {
        stepDevice()
        const m = errMessage((e as Error).message) || t('signup.error')
        const er = root.querySelector('.error') as HTMLElement
        er.textContent = m; er.hidden = false
      }
    }
    draw(back(() => void stepConfirm()), ...head('device', t('signup.device.title'), t('signup.device.sub')),
      form(run, out.el, go))
    name.focus()
  }

  const stepDone = () => {
    draw(undefined, lockup(), h('span', { class: 'locktile' }, icon('lock', 34)), h('h1', {}, t('signup.done.title')), h('p', { class: 'sub' }, t('signup.done.sub')),
      h('button', { class: 'primary', type: 'button', onclick: () => void done() }, t('signup.done.open')))
  }

  stepEmail()
}
