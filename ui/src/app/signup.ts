// Create an account (PM-A31..A44, PM-K01..K06): email, code, terms, master key (12 words, shown once, ticked as saved), password
// for this device, device name, done.
// Every key and account step goes through PassApi (wasm); the screen only collects text.
import type { PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { copyText } from './clipboard.ts'
import { h, icon } from './dom.ts'
import { authShell } from './authshell.ts'
import { callout, field, strengthMeter } from './ui.ts'
import { t } from '../i18n.ts'
import { tooMany } from '../rate-limit.ts'

type Step = 'email' | 'verify' | 'terms' | 'phrase' | 'password' | 'device' | 'creating' | 'done'
const NAMES: Record<string, string> = { email: 'email', verify: 'verify', terms: 'terms', phrase: 'phrase', password: 'password', device: 'device' }
const NUM: Record<string, number> = { email: 1, verify: 2, terms: 3, phrase: 4, password: 5, device: 6 }
const TERMS_URL = 'https://beebeeb.io/terms'
const PRIVACY_URL = 'https://beebeeb.io/privacy'
/** Fallback only: the real minimum is core's `minLength()` via PassApi.signUpMinLength. */
const MIN_PASSWORD = 12
/** The server mails no second code within a minute and does not say so (core: `resend_after_secs`). */
const RESEND_SECONDS = 60

const raw = (e: unknown): string => {
  const m = (e as Error)?.message ?? String(e)
  return `${m} ${errMessage(m)}`.toLowerCase()
}
/** The sign-up in progress is gone (the browser stopped the extension's idle worker): no step can go on, only a new start. */
const isGone = (e: unknown): boolean => /sign-up not (started|complete)|wrong_state/.test(raw(e))
/** The last step was refused before an account was made. Any other failure there leaves that open: the answer may have been lost. */
const notCreated = (e: unknown): boolean => tooMany(e) !== undefined || refused(e) !== undefined || /sign-up not (started|complete)|ticket_expired/.test(raw(e))
/** Core's codes for "no account can be made like this", each with a sentence of its own (`signup.no.*`). */
const REFUSED = /\b(region_unavailable|disposable_email|account_exists|signup_web_only|terms_version_stale|invalid_email)\b/
const refused = (e: unknown): string | undefined => {
  const code = REFUSED.exec(raw(e))?.[1]
  return code && t('signup.no.' + code)
}
const why = (e: unknown): string => tooMany(e) ?? refused(e) ?? (errMessage((e as Error).message) || t('signup.error'))

export function signupScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, done: () => Promise<void>): void {
  void opts
  let email = ''
  let codeLength = 0 // from core's policy, set by signUpStart
  let phrase: string[] = []
  let shown = false // this sign-up's master key was on screen: a restart must say those words will not work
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
  const head = (step: Step, title: string, sub: string) => [bar(step), h('h1', { tabindex: '-1' }, title), h('p', { class: 'sub' }, sub)]
  /** Runs `fn` with the submit button disabled; failures go to `out`. */
  const guard = (btn: HTMLElement, out: Out, fn: () => Promise<void>, map?: (e: unknown) => string) => async () => {
    btn.setAttribute('disabled', '')
    out.setError()
    try { await fn() } catch (e) {
      if (isGone(e)) return restart()
      show(out, map?.(e) ?? why(e))
      btn.removeAttribute('disabled')
    }
  }
  const form = (onSubmit: () => void, ...kids: (Node | string)[]) => {
    const f = h('form', { class: 'auth-form', novalidate: true }, ...kids)
    f.addEventListener('submit', (ev) => { ev.preventDefault(); onSubmit() })
    return f
  }

  /** Back to the start. The sign-up that was under way cannot be used again. */
  const restart = (reason?: string) => {
    const next = t(shown ? 'signup.pw.restart' : 'signup.stopped')
    stepEmail(reason ? `${reason} ${next}` : next)
  }

  const toEmail = () => shown ? restart() : stepEmail()

  const stepEmail = (notice?: string) => {
    shown = false
    phrase = []
    const em = h('input', { type: 'email', autocomplete: 'email', value: email, required: true })
    const out = txt({ label: t('signup.email.label'), icon: 'mail', input: em, hint: t('signup.email.hint', { n: codeLength || 8 }) })
    const go = h('button', { class: 'primary', type: 'submit' }, t('signup.email.go'))
    const run = guard(go, out, async () => {
      const v = em.value.trim()
      if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(v)) throw new Error(t('signup.email.invalid'))
      codeLength = await pass.signUpStart(v)
      email = v
      stepVerify()
    }, (e) => (e as Error).message === t('signup.email.invalid') ? t('signup.email.invalid') : why(e))
    draw(back(() => void done(), t('signup.welcome')), bar('email'), h('h1', {}, t('signup.title')), h('p', { class: 'sub' }, t('signup.email.sub')),
      h('div', { class: 'hint', role: 'status', hidden: !notice }, notice ?? ''),
      form(run, out.el, go),
      h('button', { class: 'link', type: 'button', onclick: () => void done() }, t('signup.signin')))
    em.focus()
  }

  const stepVerify = (notice = '') => {
    // A new code is a new sign-up with a new master key: never ask for it silently once words were on screen.
    if (shown) return restart()
    const code = h('input', { type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code', maxlength: String(codeLength), required: true })
    const out = txt({ label: t('signup.verify.label', { n: codeLength }), input: code })
    const info = h('div', { class: 'hint', role: 'status', hidden: !notice }, notice)
    const go = h('button', { class: 'primary', type: 'submit', disabled: true }, t('signup.verify.go'))
    code.addEventListener('input', () => (code as HTMLInputElement).value.trim().length >= codeLength ? go.removeAttribute('disabled') : go.setAttribute('disabled', ''))
    const run = guard(go, out, async () => { await pass.signUpVerifyEmail((code as HTMLInputElement).value); stepTerms() },
      (e) => /wrong_code/.test(raw(e)) ? t('signup.verify.wrong') : why(e))
    const resend = h('button', { class: 'link', type: 'button', hidden: true, onclick: async () => {
      try { codeLength = await pass.signUpStart(email); stepVerify(t('signup.verify.resent')) } catch (e) { show(out, why(e)) }
    } }, t('signup.verify.resend'))
    const timer = h('span', { class: 'mono' })
    const wait = h('div', { class: 'hint' }, ...t('signup.verify.wait', { time: '\u0000' }).split('\u0000').flatMap((x, i) => i ? [timer, x] : [x]))
    let left = RESEND_SECONDS
    const tick = () => {
      timer.textContent = `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}`
      if (left <= 0) { wait.hidden = true; resend.hidden = false; return }
      left--; setTimeout(() => { if (timer.isConnected) tick() }, 1000)
    }
    tick()
    draw(back(toEmail), ...head('verify', t('signup.verify.title'), t('signup.verify.sub', { email })),
      form(run, out.el, info, wait, go),
      resend,
      h('button', { class: 'link', type: 'button', onclick: toEmail }, t('signup.verify.other')))
    code.focus()
  }

  const stepTerms = () => {
    const agree = h('input', { type: 'checkbox', id: 'su-agree' }) as HTMLInputElement
    const know = h('input', { type: 'checkbox', id: 'su-know' }) as HTMLInputElement
    const out = txt({ input: h('input', { type: 'hidden' }) })
    const go = h('button', { class: 'primary', type: 'submit', disabled: true }, t('signup.continue'))
    const sync = () => agree.checked && know.checked ? go.removeAttribute('disabled') : go.setAttribute('disabled', '')
    agree.addEventListener('change', sync); know.addEventListener('change', sync)
    const run = guard(go, out, async () => { await pass.signUpAcceptTerms(); await stepPhrase() })
    const link = (href: string, ic: string, title: string, sub: string) => h('a', { class: 'row', href, target: '_blank', rel: 'noopener noreferrer' },
      icon(ic, 18), h('span', { class: 'txt' }, h('span', { class: 't' }, title), h('span', { class: 's' }, sub)), icon('chevron-right', 16).cloneNode(true))
    const check = (box: HTMLInputElement, text: string) => h('label', { class: 'row su-check', for: box.id }, box, text)
    // Not to the code step: the server takes a code only once.
    draw(back(toEmail, t(shown ? 'signup.again' : 'signup.back')), ...head('terms', t('signup.terms.title'), t('signup.terms.sub')),
      form(run,
        h('div', { class: 'group' }, link(TERMS_URL, 'file', t('signup.terms.tos'), t('signup.terms.opens', { url: 'beebeeb.io/terms' })),
          link(PRIVACY_URL, 'shield', t('signup.terms.privacy'), t('signup.terms.opens', { url: 'beebeeb.io/privacy' }))),
        h('div', { class: 'group' }, check(agree, t('signup.terms.agree')), check(know, t('signup.terms.know'))), out.el, go))
    focusHead()
  }

  const stepPassword = () => {
    const min = pass.signUpMinLength?.() ?? MIN_PASSWORD
    const pw = h('input', { type: 'password', autocomplete: 'new-password', required: true }) as HTMLInputElement
    const pw2 = h('input', { type: 'password', autocomplete: 'new-password', required: true }) as HTMLInputElement
    const out = txt({ label: t('signup.pw.confirm'), icon: 'lock', input: pw2 })
    const meter = h('div', { class: 'su-meterhost' })
    const weakMsg = h('div', { class: 'error', hidden: true }, t('signup.pw.easy'))
    const eye = h('button', { class: 'act', type: 'button', title: t('signup.pw.show'), 'aria-label': t('signup.pw.show'), onclick: () => {
      const shown = pw.getAttribute('type') === 'text'
      pw.setAttribute('type', shown ? 'password' : 'text')
      pw2.setAttribute('type', shown ? 'password' : 'text')
      eye.setAttribute('aria-label', t(shown ? 'signup.pw.show' : 'signup.pw.hide'))
      eye.replaceChildren(icon(shown ? 'eye' : 'eye-off'))
    } }, icon('eye'))
    const go = h('button', { class: 'primary', type: 'submit', disabled: true }, t('signup.continue'))
    let seq = 0
    let ok = false
    let known = false
    const sync = () => ok && !known ? go.removeAttribute('disabled') : go.setAttribute('disabled', '')
    const paint = () => {
      const v = pw.value
      const mine = ++seq
      known = false; ok = false; weakMsg.hidden = true; pwf.setError()
      if (!v) { meter.replaceChildren(); sync(); return }
      if (v.length < min) {
        meter.replaceChildren(strengthMeter(1, t('signup.pw.needs', { n: min, k: min - v.length })))
        sync(); return
      }
      void pass.strength(v).catch(() => undefined).then((s) => {
        if (mine !== seq) return
        const score = s ? Math.max(0, Math.min(4, Math.round(s.score))) : 2
        weakMsg.hidden = score > 1
        ok = score > 1
        meter.replaceChildren(strengthMeter(score as 0 | 1 | 2 | 3 | 4, t('signup.pw.strength.' + score)))
        sync()
      })
    }
    pw.addEventListener('input', paint)
    const run = guard(go, out, async () => {
      if (pw.value !== pw2.value) throw new Error(t('signup.pw.mismatch'))
      await pass.signUpSetPassword(pw.value)
      stepDevice()
    }, (e) => {
      const r = raw(e)
      if (r.includes(t('signup.pw.mismatch').toLowerCase())) return t('signup.pw.mismatch')
      if (/breach/.test(r)) { known = true; meter.replaceChildren(strengthMeter(1, t('signup.pw.known'))); queueMicrotask(sync); pwf.setError(t('signup.pw.breached')); return '' }
      if (/short|min_?len|too_?short/.test(r)) return t('signup.pw.short', { n: min })
      if (/weak/.test(r)) return t('signup.pw.weak')
      return why(e)
    })
    const pwf = txt({ label: t('signup.pw.label'), icon: 'lock', input: pw, actions: [eye] })
    draw(back(() => restart(), t('signup.again')), ...head('password', t('signup.pw.title'), t('signup.pw.sub')),
      form(run, h('input', { type: 'text', name: 'username', autocomplete: 'username', value: email, readonly: true, tabindex: '-1', 'aria-hidden': 'true', class: 'pw-username' }), pwf.el, meter, weakMsg, out.el, h('p', { class: 'su-note' }, t('signup.pw.note')), go))
    pw.focus()
  }

  const focusHead = () => (root.querySelector('h1') as HTMLElement | null)?.focus()
  const stepPhrase = async () => {
    phrase = await pass.signUpPhrase()
    shown = true
    const wrote = h('input', { type: 'checkbox', id: 'su-wrote' })
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    const out: Out = { setError(m) { err.textContent = m ?? ''; err.hidden = !m } }
    const go = h('button', { class: 'primary', type: 'button', disabled: true }, t('signup.continue'))
    // Core drops the words at this point: from here on Back starts the sign-up again.
    go.addEventListener('click', guard(go, out, async () => { await pass.signUpAcknowledgeSaved(); phrase = []; stepPassword() }))
    wrote.addEventListener('change', () => (wrote as HTMLInputElement).checked ? go.removeAttribute('disabled') : go.setAttribute('disabled', ''))
    const sm = (ic: string, label: string, fn: () => void) => h('button', { type: 'button', class: 'sm', onclick: fn }, icon(ic, 14), label)
    const saveFile = () => {
      const url = URL.createObjectURL(new Blob([phrase.join(' ') + '\n'], { type: 'text/plain' }))
      const a = h('a', { href: url, download: 'beebeeb-master-key.txt' }) as HTMLAnchorElement
      a.click(); setTimeout(() => URL.revokeObjectURL(url), 1000)
    }
    draw(back(() => stepTerms()), ...head('phrase', t('signup.phrase.title'), t('signup.phrase.sub')),
      h('ol', { class: 'su-words' }, ...phrase.map((w, i) => h('li', {}, h('span', { class: 'n' }, String(i + 1)), h('span', { class: 'w' }, w)))),
      h('div', { class: 'su-actions' },
        sm('link', t('signup.phrase.copy'), () => void copyText(pass, phrase.join(' '), t('signup.phrase.copied'))),
        sm('download', t('signup.phrase.save'), saveFile),
        sm('file', t('signup.phrase.print'), () => window.print())),
      h('p', { class: 'su-note' }, t('signup.phrase.warn')),
      h('label', { class: 'su-check', for: 'su-wrote' }, wrote, t('signup.phrase.wrote')), err, go)
    focusHead()
  }

  const stepDevice = () => {
    const name = h('input', { type: 'text', autocomplete: 'off', maxlength: '64', value: t('signup.device.default'), required: true })
    const out = txt({ label: t('signup.device.label'), icon: 'laptop', input: name, hint: t('signup.device.hint') })
    const go = h('button', { class: 'primary', type: 'submit' }, t('signup.device.create'))
    const run = async () => {
      const n = name.value.trim()
      if (!n) return
      // Offline the call would fail and use the sign-up up: keep it for when the connection is back.
      if (typeof navigator !== 'undefined' && navigator.onLine === false) return out.setError(t('recover.offline'))
      go.setAttribute('disabled', '')
      out.setError()
      draw(undefined, h('div', { class: 'su-spin', role: 'status', 'aria-label': t('signup.creating.title') }), h('h1', {}, t('signup.creating.title')), h('p', { class: 'sub' }, t('signup.creating.sub')))
      try { await pass.signUpFinish(n); stepDone() } catch (e) {
        // Core uses the sign-up up with this call, so the same button cannot work twice.
        if (!notCreated(e)) return stepUnsure()
        restart(tooMany(e) ?? refused(e) ?? (/ticket_expired/.test(raw(e)) ? t('signup.expired') : undefined))
      }
    }
    draw(back(stepPassword, t('signup.name.password')), ...head('device', t('signup.device.title'), t('signup.device.sub')),
      form(run, out.el, go))
    name.focus()
  }

  /** No clear answer to the last step: the account may exist, so signing in comes before the saved words are given up. */
  const stepUnsure = () => {
    draw(undefined, h('h1', { tabindex: '-1' }, t('signup.unsure.title')), h('p', { class: 'sub', role: 'status' }, t('signup.unsure.sub', { email })),
      h('button', { class: 'primary', type: 'button', onclick: () => void done() }, t('signup.unsure.signin')),
      h('button', { class: 'link', type: 'button', onclick: () => restart() }, t('signup.again')))
    focusHead()
  }

  const stepDone = () => {
    const ok = h('span', { class: 'su-ok' }, icon('check', 30))
    const heading = h('h1', { tabindex: '-1' }, t('signup.done.title'))
    draw(undefined, ok, heading, h('p', { class: 'sub' }, t('signup.done.sub', { email })),
      callout({ tone: 'warn', icon: 'shield', title: t('signup.done.note.title'), body: t('signup.done.note.body') }),
      h('button', { class: 'primary', type: 'button', onclick: () => void done() }, t('signup.done.open')))
    heading.focus()
  }

  stepEmail()
}
