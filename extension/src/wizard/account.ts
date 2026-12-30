// Wizard step 2: sign in with a beebeeb.io account, or create a Pass vault through the existing sign-up. The privacy model sits next to it.
import type { PassApi } from '../../../ui/src/pass.ts'
import { h, icon } from '../../../ui/src/app/dom.ts'
import { classify, parsePhrase, phraseFailure } from '../../../ui/src/app/auth.ts'
import { plainError } from '../../../ui/src/app/format.ts'
import { tooManyUntil } from '../../../ui/src/rate-limit.ts'
import { halfSignIn, isWrongCode, verifyCode } from '../../../ui/src/second-factor.ts'
import { t } from '../../../ui/src/i18n.ts'
import { askSignOut, signingOut } from '../../../ui/src/app/signout.ts'
import { typingInTab } from '../typing.ts'
import { signupScreen } from '../../../ui/src/app/signup.ts'
import { linkScreen } from '../../../ui/src/app/link.ts'
import type { AppOptions } from '../../../ui/src/app/ctx.ts'
import type { WizardCtx } from './index.ts'

const ALL_WORDS = 'Enter all 12 words of your master key.'
const OPTS = { host: 'extension', accountUrl: 'https://app.beebeeb.io' } as AppOptions

/** The words under a failed sign-in, in the wizard's plain voice. */
export function signInError(e: unknown): string {
  const c = classify(e)
  if (c.kind === 'wrong') return 'That email or password is not right.'
  if (c.kind === 'offline') return 'Cannot reach Beebeeb. Check your connection and try again.'
  if (c.kind === 'rate') return tooManyUntil(c.until)
  if (c.kind === 'locked') return 'This account is locked. Unlock it at app.beebeeb.io.'
  if (c.kind === 'deleted') return 'This account was deleted.'
  return plainError(e)
}

const card = (ic: string, title: string, sub: string) =>
  h('div', { class: 'wz-opt' }, h('span', { class: 'ico' }, icon(ic, 20)), h('div', { class: 'col' }, h('b', {}, title), h('div', { class: 'd2' }, sub)))
const chev = () => h('div', { class: 'wz-chev' }, icon('chevron-down', 16))

function model(): HTMLElement {
  return h('div', { class: 'wz-vis' }, h('div', { class: 'wz-flow' },
    card('laptop', 'This browser', "Your password unlocks the key. Beebeeb can't read what is in your vault."), chev(),
    card('lock', 'Encrypted blob', 'Sealed on your device with AES-256-GCM.'), chev(),
    card('server', 'Beebeeb servers in Europe', 'They store the blob. They cannot open it.')))
}

/** A framed field: label over a borderless input, optional trailing buttons. */
function inf(label: string, ic: string, input: HTMLInputElement, ...actions: HTMLElement[]): HTMLElement {
  input.id = input.id || 'wz-' + label.toLowerCase().replace(/\W+/g, '-')
  return h('div', { class: 'wz-inf' }, icon(ic, 18), h('div', { class: 'col' }, h('label', { for: input.id }, label), input), ...actions)
}

function seg(on: 'in' | 'create', pick: (k: 'in' | 'create') => void): HTMLElement {
  const b = (k: 'in' | 'create', t: string) => h('button', { type: 'button', role: 'tab', 'aria-selected': on === k ? 'true' : 'false', class: on === k ? 'on' : '', onclick: () => pick(k) }, t)
  return h('div', { class: 'wz-seg', role: 'tablist' }, b('in', 'Sign in'), b('create', 'Create a Pass vault'))
}

export function step(w: WizardCtx): HTMLElement {
  const { pass } = w
  const main = h('div', { class: 'wz-split' })
  const put = (...kids: Node[]) => main.replaceChildren(...kids)
  let email = ''

  const finish = async (who: string) => { w.summary.account = who; w.next() }
  const afterSignIn = async (password: string): Promise<'ok' | 'phrase'> => {
    let st = await pass.state()
    if (st === 'locked' && !(await pass.needsPhrase())) {
      try { await pass.unlock(password); st = await pass.state() } catch { /* step 4 asks again */ }
    }
    if (st === 'locked' && (await pass.needsPhrase())) return 'phrase'
    return 'ok'
  }

  function column(title: string, lead: string, ...kids: Node[]): HTMLElement {
    return h('div', { class: 'wz-cl' }, h('div', {}, h('h1', {}, title), h('p', { class: 'wz-lead' }, lead), ...kids))
  }
  const busy = (btn: HTMLElement, err: HTMLElement, fn: () => Promise<void>, say = signInError) => async () => {
    btn.setAttribute('disabled', ''); err.hidden = true
    try { await fn() } catch (e) { err.textContent = say(e); err.hidden = false; btn.removeAttribute('disabled') }
  }

  /** `typed`: the 12 words from the master key step, when that step needs the password again. */
  function signIn(note?: string, typed = ''): void {
    const em = h('input', { type: 'email', autocomplete: 'username', value: email, required: true, placeholder: 'you@beebeeb.io' })
    const pw = h('input', { type: 'password', autocomplete: 'current-password', required: true })
    const eye = h('button', { type: 'button', class: 'wz-eye', 'aria-label': 'Show password' }, icon('eye', 16))
    eye.addEventListener('click', () => {
      const show = pw.type === 'password'
      pw.type = show ? 'text' : 'password'
      eye.setAttribute('aria-label', show ? 'Hide password' : 'Show password')
      eye.replaceChildren(icon(show ? 'eye-off' : 'eye', 16))
    })
    const err = h('div', { class: 'wz-err', role: 'alert', hidden: true })
    const go = h('button', { class: 'wz-pbtn', type: 'submit' }, 'Sign in')
    const form = h('form', { class: 'wz-form', novalidate: true },
      h('div', { class: 'wz-fields' }, inf('Email', 'mail', em), inf('Account password', 'lock', pw, eye)),
      err,
      h('p', { class: 'wz-why' }, 'Your password never leaves this device. We cannot reset it for you, so keep your master key (12 words) somewhere safe.'),
      h('div', { class: 'wz-acts' }, go, h('button', { class: 'wz-ghost', type: 'button', onclick: () => create() }, 'I need an account')),
      // First-class: a QR on this screen, approved on a device that is already signed in. No email, no password typed here.
      h('button', { class: 'wz-ghost wz-device', type: 'button', onclick: () => device() }, icon('smartphone', 16), 'Sign in with another device'))
    form.addEventListener('submit', (ev) => {
      ev.preventDefault()
      void busy(go, err, async () => {
        const kept = em.value.trim().toLowerCase() === email.toLowerCase() ? typed : '' // another account: other words
        email = em.value.trim()
        if (!email || !pw.value) throw new Error('invalid credentials')
        const password = pw.value
        if ((await pass.signIn(email, password)) === 'second_factor') return twoFactor(password, kept)
        await proceed(password, kept)
      })()
    })
    put(column('Sign in, or start a new vault.', 'Use your beebeeb.io account. New here? Create a Pass vault.',
      seg('in', (k) => k === 'create' && create()), ...(note ? [h('p', { class: 'wz-note', role: 'status' }, note)] : []), form), model())
    ;(email ? pw : em).focus()
  }

  async function proceed(password: string, typed = ''): Promise<void> {
    const r = await afterSignIn(password)
    if (r === 'phrase') return phrase(password, typed)
    await finish(email)
  }

  /** `typed`: the 12 words from the next step, when that step had to sign in again. */
  function twoFactor(password: string, typed = ''): void {
    const half = halfSignIn()
    const code = h('input', { type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code', required: true })
    const err = h('div', { class: 'wz-err', role: 'alert', hidden: true })
    const go = h('button', { class: 'wz-pbtn', type: 'submit' }, 'Verify')
    const form = h('form', { class: 'wz-form', novalidate: true }, h('div', { class: 'wz-fields' }, inf('Two-factor code', 'shield', code)), err,
      h('div', { class: 'wz-acts' }, go, h('button', { class: 'wz-ghost', type: 'button', onclick: () => { void pass.lock().then(() => signIn(), () => signIn()) } }, 'Back')))
    form.addEventListener('submit', (ev) => { ev.preventDefault(); void busy(go, err, async () => { await verifyCode(pass, code.value.replace(/\s+/g, ''), half, { email, password }); await proceed(password, typed) }, (e) => (isWrongCode(e) ? t('auth.twofa.wrong') : signInError(e)))() })
    put(column('Enter your two-factor code.', 'Enter the code from your authenticator app, or a backup code.', form), model())
    code.focus()
  }

  /** An empty password: the sign-in was made elsewhere (the popup), and the worker still holds the password. */
  function phrase(password: string, typed = ''): void {
    const words = h('textarea', { rows: '3', autocomplete: 'off', spellcheck: 'false', placeholder: 'twelve words, in order' })
    const err = h('div', { class: 'wz-err', role: 'alert', hidden: true })
    const go = h('button', { class: 'wz-pbtn', type: 'submit' }, 'Unlock this browser')
    const form = h('form', { class: 'wz-form', novalidate: true }, h('div', { class: 'wz-fields' }, h('div', { class: 'wz-inf area' }, h('div', { class: 'col' }, h('label', { for: 'wz-phrase' }, 'Master key'), words))), err,
      h('div', { class: 'wz-acts' }, go, h('button', { class: 'wz-ghost', type: 'button', onclick: () => { void pass.lock().then(() => signIn(), () => signIn()) } }, 'Back')))
    words.id = 'wz-phrase'
    words.value = typed
    const submit = busy(go, err, async () => {
      if (!password && (await pass.state()) === 'unlocked') return finish(await pass.email()) // opened in the popup meanwhile
      const list = parsePhrase(words.value)
      if (list.length !== 12) throw new Error(ALL_WORDS)
      const open = () => pass.unlockWithPhrase(list.join(' '), password)
      try { await open() } catch (e) {
        const m = (e as Error).message
        const gone = /not[_ ]signed[_ ]in/i.test(m)
        if (!password && (gone || /password_needed/.test(m))) return signIn('Enter your password once more. You do not have to type the 12 words again.', words.value)
        if (!gone) throw e
        // The sign-in went with the idle worker: make it again with the same password.
        if ((await pass.signIn(email, password)) === 'second_factor') return twoFactor(password, words.value)
        await open()
      }
      await finish(email)
    }, (e) => ((e as Error)?.message === ALL_WORDS ? ALL_WORDS : phraseFailure(e) === 'words' ? 'Those words do not open this account.' : signInError(e)))
    form.addEventListener('submit', (ev) => { ev.preventDefault(); void submit() })
    put(column('Enter your master key.', 'This browser has not opened this account before, so Pass needs the 12 words once.', form), model())
    words.focus()
    if (typed) void submit()
  }

  function create(): void {
    const slot = h('div', { class: 'wz-embed' })
    put(slot)
    signupScreen(slot, pass, OPTS, async () => {
      // The sign-up calls this when it ends, or when the person backs out to "Sign in".
      const st = await pass.state()
      if (st === 'signed-out') return signIn()
      await finish(await pass.email().catch(() => email))
    })
  }

  function device(): void {
    const slot = h('div', { class: 'wz-embed' })
    put(slot)
    linkScreen(slot, pass, OPTS, async () => {
      // Ends on approval (signed in and unlocked) or when the person backs out to "Sign in".
      const st = await pass.state()
      if (st === 'unlocked') return finish(await pass.email().catch(() => email))
      return signIn()
    }, true)
  }

  function signedIn(who: string): void {
    put(column('You are signed in.', 'This browser is signed in as ' + who + '.',
      h('div', { class: 'wz-acts' }, h('button', { class: 'wz-pbtn', type: 'button', onclick: () => void finish(who) }, 'Continue'),
        h('button', { class: 'wz-ghost', type: 'button', onclick: async () => { if (await askSignOut(pass, undefined, typingInTab())) { await signingOut(() => pass.signOut()); signIn() } } }, 'Use another account'))), model())
  }

  // Resuming: a browser that is already signed in does not ask again.
  void (async () => {
    try {
      const st = await pass.state()
      // A sign-in that still waits for the 12 words is also 'locked': ask for them here, or no later step can work.
      if (st === 'locked' && (await pass.needsPhrase())) { email = await pass.email(); return phrase('') }
      if (st === 'locked' || st === 'unlocked') return signedIn(await pass.email())
    } catch { /* fall through to the form */ }
    signIn()
  })()
  return main
}
