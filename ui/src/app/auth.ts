import type { PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import { t } from '../i18n.ts'
import { isWrongPassword, rateLimitedUntil, tooManyUntil } from '../rate-limit.ts'
import { halfSignIn, isWrongCode, verifyCode } from '../second-factor.ts'
import { plainError } from './format.ts'
import type { AppOptions } from './ctx.ts'
import { h, icon } from './dom.ts'
import { callout, field } from './ui.ts'
import { offerAfterSignIn } from './lockscreen.ts'
import { clearSiteIcons } from './icons.ts'
import { linkScreen } from './link.ts'
import { authShell } from './authshell.ts'
import { askSignOut, signingOut } from './signout.ts'
import { recoverScreen } from './recover.ts'
import { signupScreen } from './signup.ts'

export type AuthKind = 'sign-in' | 'unlock' | 'phrase' | '2fa'
type View = 'welcome' | 'sign-in' | 'unlock' | '2fa' | 'backup' | 'phrase' | 'lost' | 'passkey-pw'

export type AuthError = { kind: 'wrong' | 'offline' | 'rate' | 'locked' | 'deleted' | 'other'; /** Seconds until the next try. */ wait: number; /** When that is, if the server said so. */ until?: number; text: string }

/** Sorts a sign-in failure into the board's states (wrong, offline, 429 with wait, locked, deleted). */
export function classify(e: unknown, online = true): AuthError {
  const raw = (e as Error)?.message ?? String(e)
  const text = errMessage(raw) || raw
  const m = `${raw} ${text}`.toLowerCase()
  const until = rateLimitedUntil(e)
  const wait = until ? Math.max(1, Math.ceil((until - Date.now()) / 1000)) : Number(/(?:retry[_ -]?after|wait)\D{0,12}(\d+)/.exec(m)?.[1] ?? /(\d+)\s*(?:s\b|sec)/.exec(m)?.[1] ?? 30) || 30
  const kind: AuthError['kind'] =
    !online || /offline|network|failed to fetch|fetch failed|load failed|timed? ?out|econn/.test(m) ? 'offline'
    : /rate[_ -]?limit|429|too many/.test(m) ? 'rate'
    : /(account|password)[_ -]?locked|locked[_ -]?out|\b423\b/.test(m) ? 'locked'
    : /deleted|\b410\b|account[_ -]?gone/.test(m) ? 'deleted'
    : /invalid|credential|wrong[_ -]?password|unauthori[sz]ed|\b401\b|not[_ -]?found/.test(m) ? 'wrong'
    : 'other'
  return { kind, wait, until, text }
}

/** What a failed phrase restore means. Only a failure that is about the words themselves is "words"; anything else (a thrown
 *  runtime error, a server refusal) must not be shown as "wrong words". Core's invalid-phrase errors and the machine code
 *  `wrong_words` are the word cases. */
export function phraseFailure(e: unknown, online = true): 'words' | 'offline' | 'other' {
  const c = classify(e, online)
  if (c.kind === 'offline') return 'offline'
  const m = `${(e as Error)?.message ?? String(e)}`.toLowerCase()
  return /wrong[_ ]words|recovery phrase|master key|mnemonic|checksum|unknown word|invalid (word|phrase)|word count|\b12 words\b/.test(m) ? 'words' : 'other'
}

/** Words from a typed or pasted phrase. A numbered list ("1. harbor", "2) maple", "3 quiet") loses its numbers. */
export function parsePhrase(text: string): string[] {
  return text.toLowerCase().split(/[\s,;]+/).map((w) => w.replace(/^\d+[.):\-]*/, '').replace(/[^a-z]/g, '')).filter(Boolean)
}

// Held only while the sign-in flow moves between screens (password -> 2FA -> phrase), never rendered or stored.
let carry: string | undefined
let welcomed = false

/** Sign-in, unlock, phrase and 2FA screens, plus welcome, passkey, lost phrase and the links to sign-up, forgot password
 *  and device link. `done` runs after a successful step (the app re-renders). */
export function authScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, kind: AuthKind, email: string, done: () => Promise<void>, recovered?: { password: string; words: string }): void {
  if (opts.host !== 'extension') void clearSiteIcons() // no vault is open here: no names of sites stay in this tab
  let em = email
  // The password just typed on the lock screen or in a recovery; after a recovery its 12 words open the vault without asking for them again.
  let words = recovered?.words ? { email, phrase: recovered.words } : undefined
  if (recovered && kind === '2fa') carry = recovered.password
  let half = halfSignIn()
  const finish = async () => { carry = undefined; words = undefined; await done() }
  const finishUnlocked = async () => { await finish(); await offerAfterSignIn(pass) }
  const leave = (fn: () => void) => { carry = undefined; words = undefined; fn() }
  /** Back to the sign-in: drops the half-open session, and the password and words this page held for it. */
  const toSignIn = async () => { carry = undefined; words = undefined; await pass.lock(); show('sign-in') }
  const external = (fn: typeof signupScreen) => leave(() => fn(root, pass, opts, done))
  const input = (attrs: Record<string, unknown>) => h('input', attrs)
  const frame = (kids: (Node | string)[], backOpt?: { label: string; onClick: () => void }, privacy = false) =>
    root.replaceChildren(authShell(kids as Node[], { back: backOpt, privacy }))
  const pwField = (label: string, autocomplete = 'current-password') => {
    const pw = input({ type: 'password', autocomplete, 'aria-invalid': false })
    const eye = h('button', { class: 'ib', type: 'button', 'aria-label': t('auth.field.show') }, icon('eye', 16))
    eye.addEventListener('click', () => {
      const show = pw.type === 'password'
      pw.type = show ? 'text' : 'password'
      eye.setAttribute('aria-label', t(show ? 'auth.field.hide' : 'auth.field.show'))
      eye.replaceChildren(icon(show ? 'eye-off' : 'eye', 16))
    })
    return { pw, label: h('label', {}, label, h('div', { class: 'auth-pw' }, pw, eye)) }
  }
  const alertBox = () => h('div', { class: 'error', role: 'alert', hidden: true })
  const banner = (cls: string, title: string, body: string, ic = 'lock') =>
    h('div', { class: `auth-banner ${cls}`, role: 'status' }, icon(ic, 16), h('div', {}, h('b', {}, title), body))

  /** What comes after a proven sign-in: phrase when this browser has no key, the app when it opened, else the password. */
  async function after(): Promise<void> {
    let st = await pass.state()
    // A sealed key and the typed password: unlock here, never show the lock screen right after a successful sign-in.
    if (st === 'locked' && carry !== undefined && !(await pass.needsPhrase())) {
      try {
        if ((await pass.unlock(carry)) === 'second_factor') return askCode()
        st = await pass.state()
      } catch { /* the lock screen below still asks */ }
    }
    if (st === 'unlocked') return finishUnlocked()
    if (await pass.needsPhrase()) {
      if (words && carry !== undefined && words.email.toLowerCase() === em.toLowerCase()) {
        const phrase = words.phrase
        words = undefined
        try { await pass.unlockWithPhrase(phrase, carry); return (await pass.state()) === 'unlocked' ? finishUnlocked() : finish() } catch (e) { return phraseView(phrase, e) }
      }
      return show('phrase')
    }
    if (carry === undefined) return show('passkey-pw')
    return finish()
  }

  const askCode = () => { half = halfSignIn(); show('2fa') }

  function show(view: View): void {
    if (view !== 'welcome') welcomed = true
    if (view === 'welcome') return welcome()
    if (view === 'sign-in' || view === 'unlock') return signIn(view)
    if (view === '2fa' || view === 'backup') return twoFactor(view === 'backup')
    if (view === 'phrase') return phraseView()
    if (view === 'lost') return lost()
    return passkeyPassword()
  }

  function welcome(): void {
    const row = (ic: string, title: string, sub: string) => h('div', { class: 'authshell-trust-row' }, icon(ic, 16), h('div', {}, h('b', {}, title), sub ? h('small', {}, sub) : ''))
    frame([h('h1', {}, t('auth.welcome.title')),
      h('p', { class: 'authshell-tag-m' }, t('auth.tagline')),
      h('div', { class: 'authshell-trust' },
        row('lock', t('auth.trust.local'), t('auth.trust.local.sub')),
        row('users', t('auth.trust.account'), t('auth.trust.account.sub')),
        row('globe', t('auth.trust.eu'), '')),
      h('p', { class: 'sub authshell-sub' }, t('auth.welcome.sub')),
      h('div', { class: 'authshell-actions' },
        h('button', { class: 'primary lg wide', type: 'button', onclick: () => external(signupScreen) }, t('auth.welcome.create')),
        h('button', { class: 'lg wide', type: 'button', onclick: () => show('sign-in') }, t('auth.welcome.signin')),
        h('p', { class: 'hint authshell-foot' }, t('auth.welcome.foot')))])
  }

  function signIn(view: 'sign-in' | 'unlock'): void {
    const unlocking = view === 'unlock'
    const emailIn = input({ type: 'email', autocomplete: 'username', value: em, readonly: unlocking, required: true })
    const pw = input({ type: 'password', autocomplete: 'current-password' })
    const eye = h('button', { class: 'act', type: 'button', 'aria-label': t('auth.field.show') }, icon('eye', 16))
    eye.addEventListener('click', () => {
      const show = pw.type === 'password'
      pw.type = show ? 'text' : 'password'
      eye.setAttribute('aria-label', t(show ? 'auth.field.hide' : 'auth.field.show'))
      eye.replaceChildren(icon(show ? 'eye-off' : 'eye', 16))
    })
    const emailF = field({ label: t('auth.field.email'), icon: 'mail', input: emailIn })
    const pwF = field({ label: t('auth.field.password'), icon: 'lock', input: pw, actions: [eye] })
    const info = callout({ tone: 'info', icon: 'info', body: t('auth.err.locked.info') })
    info.hidden = true
    const gone = callout({ tone: 'bad', icon: 'info', body: t('auth.err.deleted') })
    gone.hidden = true
    const off = callout({ tone: 'bad', icon: 'cloud-off', title: t('auth.err.offline.title'), body: t('auth.err.offline.body') })
    const go = h('button', { class: 'primary lg wide', type: 'submit' }, t(unlocking ? 'auth.unlock.submit' : 'auth.signin.submit'))
    const ended = h('div', { hidden: true })
    const askEnded = async () => {
      const i = await pass.lockInfo()
      if (!i.ended) return
      ended.replaceChildren(banner('', t('auth.signin.ended'), t('auth.signin.ended.body') + (i.lost ? ' ' + t('lockscreen.lost') : '')))
      ended.hidden = false
    }
    if (!unlocking) void askEnded().catch(() => undefined) // not known: the plain sign-in
    let timer: ReturnType<typeof setInterval> | undefined
    const setOffline = (on: boolean) => { off.toggleAttribute('hidden', !on); go.toggleAttribute('disabled', on) }
    /** Without a network the button waits for it. A server that did not answer gives no such signal: then it stays, to try again. */
    const offline = () => {
      const away = typeof navigator !== 'undefined' && navigator.onLine === false
      setOffline(true)
      if (away) addEventListener('online', () => setOffline(false), { once: true })
      else go.removeAttribute('disabled')
    }
    if (typeof navigator !== 'undefined' && navigator.onLine === false) offline(); else setOffline(false)
    const idle = () => { go.textContent = t(unlocking ? 'auth.unlock.submit' : 'auth.signin.submit'); go.removeAttribute('disabled') }
    const clear = () => { clearInterval(timer); emailF.setError(); pwF.setError(); info.hidden = true; gone.hidden = true }
    const showErr = (e: unknown) => {
      const c = classify(e, typeof navigator === 'undefined' || navigator.onLine !== false)
      clear()
      if (c.kind === 'offline') { idle(); offline(); return }
      if (c.kind === 'rate') {
        // One timer drives both the message and the button, so the two never disagree.
        // Without a known time the sentence stays until the person types or tries again: nothing may count down to a guess.
        if (!c.until) { idle(); pwF.setError(tooManyUntil()); return }
        let n = c.wait
        go.textContent = t(unlocking ? 'auth.unlock.submit' : 'auth.signin.submit')
        go.setAttribute('disabled', '')
        const tick = () => {
          if (!pw.isConnected || n <= 0) { clearInterval(timer); pwF.setError(); idle(); return }
          pwF.setError(tooManyUntil(c.until))
          n--
        }
        tick()
        timer = setInterval(tick, 1000)
        return
      }
      idle()
      if (c.kind === 'wrong') pwF.setError(t(unlocking ? 'auth.err.wrong.unlock' : 'auth.err.wrong'))
      else if (c.kind === 'locked') { pwF.setError(t('auth.err.locked')); info.hidden = false }
      else if (c.kind === 'deleted') gone.hidden = false
      else pwF.setError(plainError(e))
    }
    const needEmail = () => { if (emailIn.value.trim()) return false; emailF.setError(t('auth.err.email')); emailIn.focus(); return true }
    const needPw = (key = 'auth.err.password') => { if (pw.value) return false; pwF.setError(t(key)); if (!emailF.el.querySelector('[aria-invalid]')) pw.focus(); return true }
    // A first-class way in: the QR is the whole sign-in (no email, no password), the approver's device signs this one in and unlocks it.
    const dev = h('button', { class: 'wide auth-device', type: 'button', onclick: () => { clear(); leave(() => linkScreen(root, pass, opts, done, true)) } }, icon('smartphone', 16), t('auth.signin.device'))
    const form = h('form', { class: 'auth-form auth-signin', novalidate: true },
      emailF.el, pwF.el, info, gone,
      h('div', { class: 'auth-actions' }, go,
        h('div', { class: 'auth-links' },
          h('button', { class: 'link', type: 'button', onclick: () => { const typed = emailIn.value.trim(); leave(() => recoverScreen(root, pass, opts, done, { email: typed })) } }, t('auth.signin.forgot')),
          ...(unlocking ? [] : [h('span', { 'aria-hidden': 'true' }, '·'), h('button', { class: 'link', type: 'button', onclick: () => external(signupScreen) }, t('auth.signin.create'))])),
        ...(unlocking ? [] : [dev])))
    for (const i of [emailIn, pw]) i.addEventListener('input', () => { if (!timer) { emailF.setError(); pwF.setError() } })
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      if (go.hasAttribute('disabled')) return
      clear()
      setOffline(false)
      timer = undefined
      const noEmail = !unlocking && needEmail()
      if (noEmail || needPw()) return
      em = emailIn.value.trim()
      go.setAttribute('disabled', '')
      go.replaceChildren(h('span', { class: 'auth-spin', 'aria-hidden': 'true' }), t('auth.signin.working'))
      try {
        const password = pw.value
        const out = await (unlocking ? pass.unlock(password) : pass.signIn(em, password))
        carry = password
        if (out === 'second_factor') return askCode()
        await after()
      } catch (e) {
        showErr(e)
      }
    })
    frame([h('h1', {}, t(unlocking ? 'auth.unlock.title' : 'auth.signin.title')),
      h('p', { class: 'sub' }, t(unlocking ? 'auth.unlock.sub' : 'auth.signin.sub')),
      ended,
      off,
      form,
      ...(unlocking ? [h('button', { class: 'link', type: 'button', onclick: async () => { if (!(await askSignOut(pass, undefined, opts.typingElsewhere?.()))) return; carry = undefined; await signingOut(() => pass.signOut()); await done() } }, t('auth.unlock.other'))] : [])],
      undefined, true)
    ;(unlocking ? pw : em ? pw : emailIn).focus()
  }

  function twoFactor(backup: boolean): void {
    const boxes = backup ? [] : Array.from({ length: 6 }, (_, i) => input({ type: 'text', inputmode: 'numeric', autocomplete: i === 0 ? 'one-time-code' : 'off',
      maxlength: 1, class: 'auth-digit', 'aria-label': t('auth.twofa.digit', { n: i + 1 }) }) as HTMLInputElement)
    const backupIn = backup ? input({ type: 'text', autocomplete: 'off', maxlength: 12, class: 'auth-code backup', 'aria-label': t('auth.twofa.backup') }) as HTMLInputElement : undefined
    const err = h('div', { class: 'auth-twofa-err', hidden: true })
    const go = h('button', { class: 'primary wide', type: 'submit', disabled: true }, t(backup ? 'auth.twofa.backup.verify' : 'auth.twofa.verify'))
    let busy = false
    const value = () => backup ? backupIn!.value.replace(/\s+/g, '') : boxes.map((b) => b.value).join('')
    const ready = () => backup ? value().length > 0 : /^\d{6}$/.test(value())
    const setInvalid = (on: boolean) => { for (const b of backup ? [backupIn!] : boxes) { if (on) b.setAttribute('aria-invalid', 'true'); else b.removeAttribute('aria-invalid') } }
    const sync = () => { if (ready() && !busy) go.removeAttribute('disabled'); else go.setAttribute('disabled', '') }
    async function submit() {
      const v = value()
      if (busy || !ready()) return
      busy = true
      go.setAttribute('disabled', '')
      err.setAttribute('hidden', '')
      try {
        await verifyCode(pass, v, half, carry === undefined ? undefined : { email: em || await pass.email(), password: carry })
        await after()
      } catch (e) {
        busy = false
        const c = classify(e)
        setInvalid(true)
        err.replaceChildren(c.kind === 'offline' || c.kind === 'rate'
          ? callout({ tone: 'bad', icon: 'info', body: c.kind === 'rate' ? tooManyUntil(c.until) : t('auth.err.offline.body') })
          : !isWrongCode(e) ? callout({ tone: 'bad', icon: 'info', body: plainError((e as Error)?.message ?? '') || c.text })
          : callout({ tone: 'bad', icon: 'info', title: t('auth.twofa.wrong.title'), body: t('auth.twofa.wrong.body') }))
        err.removeAttribute('hidden')
        sync();
        (backup ? backupIn! : boxes[5]!).focus()
      }
    }
    const touched = () => { setInvalid(false); err.setAttribute('hidden', ''); sync() }
    boxes.forEach((b, i) => {
      b.addEventListener('input', () => {
        const d = b.value.replace(/\D/g, '')
        if (d.length > 1) {
          // One-time-code autofill delivers the whole code into one box: spread it like a paste.
          const all = d.slice(0, 6)
          boxes.forEach((x, j) => { x.value = all[j] ?? '' })
          boxes[Math.min(all.length, 5)]!.focus()
          touched()
          if (all.length === 6) void submit()
          return
        }
        b.value = d
        if (d && i < 5) boxes[i + 1]!.focus()
        touched()
        if (/^\d{6}$/.test(value())) void submit()
      })
      b.addEventListener('keydown', (ev) => { if (ev.key === 'Backspace' && !b.value && i > 0) boxes[i - 1]!.focus() })
      b.addEventListener('paste', (ev) => {
        const d = (ev.clipboardData?.getData('text') ?? '').replace(/\D/g, '').slice(0, 6)
        if (!d) return
        ev.preventDefault()
        boxes.forEach((x, j) => { x.value = d[j] ?? '' })
        boxes[Math.min(d.length, 5)]!.focus()
        touched()
        if (d.length === 6) void submit()
      })
    })
    backupIn?.addEventListener('input', touched)
    const entry = backup
      ? field({ label: t('auth.twofa.backup'), input: backupIn! }).el
      : h('div', { class: 'auth-digits', role: 'group', 'aria-label': t('auth.twofa.code') }, ...boxes)
    const form = h('form', { class: 'auth-form' }, entry, err, h('p', { class: 'auth-hint' }, t(backup ? 'auth.twofa.backup.hint' : 'auth.twofa.hint')),
      h('button', { class: 'text', type: 'button', onclick: () => show(backup ? '2fa' : 'backup') }, t(backup ? 'auth.twofa.useApp' : 'auth.twofa.useBackup')), go)
    form.addEventListener('submit', (ev) => { ev.preventDefault(); void submit() })
    // Leaving the flow drops the half-open session and with it the held password.
    frame([h('h1', {}, t('auth.twofa.title')), h('p', { class: 'sub' }, t(backup ? 'auth.twofa.backup.sub' : 'auth.twofa.sub')), form],
      { label: t('auth.back.signin'), onClick: toSignIn })
    ;(backup ? backupIn! : boxes[0]!).focus()
  }

  /** `typed` and `failed`: the words that were tried already, and why they did not open the vault. */
  function phraseView(typed = '', failed?: unknown): void {
    const boxes = Array.from({ length: 12 }, (_, i) => input({ type: 'text', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false',
      'aria-label': t('auth.phrase.word', { n: i + 1 }) }))
    const fill = (words: string[]) => { boxes.forEach((b, i) => { b.value = words[i] ?? '' }); sync(); boxes[Math.min(words.length, 11)]!.focus() }
    const own = carry === undefined ? pwField(t('auth.field.password')) : undefined
    const err = h('div', { hidden: true })
    const go = h('button', { class: 'primary wide', type: 'submit', disabled: true }, icon('key', 16), t('auth.phrase.submit'))
    const sync = () => { go.toggleAttribute('disabled', !boxes.every((b) => b.value.trim()) || (own ? !own.pw.value : false)) }
    boxes.forEach((b) => {
      b.addEventListener('input', sync)
      // A pasted list (numbered or not) fills every box; the text itself is never shown anywhere else.
      b.addEventListener('paste', (ev) => {
        const words = parsePhrase(ev.clipboardData?.getData('text') ?? '')
        if (words.length < 2) return
        ev.preventDefault()
        fill(words.slice(0, 12))
      })
    })
    own?.pw.addEventListener('input', sync)
    const stale = h('div', { hidden: true })
    void pass.staleKey().then((s) => { if (s) { stale.removeAttribute('hidden'); stale.replaceChildren(banner('warn', t('auth.phrase.stale'), t('auth.phrase.stale.body'), 'key')) } }, () => {})
    const form = h('form', { class: 'auth-form' }, err, h('div', { class: 'auth-words' },
      ...boxes.map((b, i) => h('label', { class: 'auth-word' }, h('span', {}, String(i + 1)), b))),
      ...(own ? [own.label] : []), go,
      h('button', { class: 'text', type: 'button', onclick: () => show('lost') }, t('auth.phrase.lost')))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      if (go.hasAttribute('disabled')) return
      go.setAttribute('disabled', '')
      err.setAttribute('hidden', '')
      const phrase = boxes.map((b) => b.value.trim().toLowerCase()).join(' ')
      const password = carry ?? own?.pw.value ?? ''
      try {
        try { await pass.unlockWithPhrase(phrase, password) } catch (e) {
          if (!password || !/not[_ ]signed[_ ]in/i.test((e as Error)?.message ?? '')) throw e
          // The sign-in went with the extension's idle worker: make it again with the same password.
          em = em || await pass.email()
          const out = await pass.signIn(em, password)
          carry = password
          if (out === 'second_factor') { words = { email: em, phrase }; return askCode() }
          await pass.unlockWithPhrase(phrase, password)
        }
        await finishUnlocked()
      } catch (e) { fail(e) }
    })
    const fail = (e: unknown) => {
      const why = phraseFailure(e)
      const c = classify(e)
      // The cause goes to the console (name and message only: errors from the restore never carry the words or keys).
      if (why === 'other') console.error('restore keys failed:', (e as Error)?.name, (e as Error)?.message ?? e)
      sync()
      err.removeAttribute('hidden')
      err.replaceChildren(why === 'offline'
        ? callout({ tone: 'bad', icon: 'cloud-off', title: t('auth.err.offline.title'), body: t('auth.err.offline.body') })
        : why === 'words'
          ? callout({ tone: 'bad', icon: 'info', title: t('auth.phrase.wrong'), body: t('auth.phrase.wrong.body') })
          : isWrongPassword(e) || c.kind === 'rate'
            ? callout({ tone: 'bad', icon: 'info', body: c.kind === 'rate' ? tooManyUntil(c.until) : t('auth.err.wrong.unlock') })
            : callout({ tone: 'bad', icon: 'info', title: t('auth.phrase.failed'), body: t('auth.phrase.failed.body') }))
    }
    frame([h('h1', {}, t('auth.phrase.title')), h('p', { class: 'sub' }, t('auth.phrase.sub')),
      h('p', { class: 'sub auth-phrase-sub' }, carry !== undefined ? t('auth.phrase.sub2') + ' ' : '', t('auth.phrase.pick'), ' ',
        h('button', { class: 'text', type: 'button', onclick: () => external(linkScreen) }, t('auth.phrase.approve')), '.'), stale,
      form], { label: t('auth.back.signin'), onClick: toSignIn })
    boxes[0]!.focus()
    if (typed) fill(parsePhrase(typed).slice(0, 12))
    if (failed !== undefined) fail(failed)
  }

  function lost(): void {
    const row = (cls: string, ic: string, title: string, sub: string) =>
      h('a', { class: `row ${cls}`, href: opts.accountUrl, target: '_blank', rel: 'noopener noreferrer' }, icon(ic, 16),
        h('div', { class: 'txt' }, h('span', { class: 't' }, title), h('span', { class: 's' }, sub)), icon('chevron-right', 16))
    frame([h('h1', {}, t('auth.lost.title')), h('p', { class: 'sub' }, t('auth.lost.sub')),
      h('div', { class: 'group auth-list' },
        row('', 'clock', t('auth.lost.billing'), t('auth.lost.billing.sub')),
        row('danger-row', 'trash', t('auth.lost.erase'), t('auth.lost.erase.sub')),
        row('danger-row', 'x', t('auth.lost.delete'), t('auth.lost.delete.sub'))),
      banner('', t('auth.lost.help'), t('auth.lost.help.body'), 'mail'),
      h('button', { class: 'wide', type: 'button', onclick: () => show('phrase') }, t('auth.lost.found'))],
      { label: t('auth.back.phrase'), onClick: () => show('phrase') })
  }

  /** A passkey without PRF proves who you are but cannot open the vault: the password still does. */
  function passkeyPassword(): void {
    const { pw, label } = pwField(t('auth.field.password'))
    const err = alertBox()
    const go = h('button', { class: 'primary wide', type: 'submit' }, t('auth.unlock.submit'))
    const form = h('form', { class: 'auth-form' }, banner('ok', t('auth.passkey.ok'), t('auth.passkey.ok.body'), 'key'), label, err, go)
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      go.setAttribute('disabled', '')
      err.setAttribute('hidden', '')
      try {
        const password = pw.value
        const out = await pass.unlock(password)
        carry = password
        if (out === 'second_factor') return askCode()
        await after()
      } catch (e) {
        go.removeAttribute('disabled')
        const c = classify(e)
        err.removeAttribute('hidden')
        err.textContent = c.kind === 'wrong' ? t('auth.err.wrong.unlock') : c.kind === 'offline' ? t('auth.err.offline.body') : c.kind === 'locked' ? t('auth.err.locked') : c.kind === 'deleted' ? t('auth.err.deleted') : plainError(e)
      }
    })
    frame([h('h1', {}, t('auth.passkey.title')), h('p', { class: 'sub' }, t('auth.passkey.sub')), form],
      { label: t('auth.back.signin'), onClick: toSignIn })
    pw.focus()
  }

  if (kind === 'sign-in') show(!email && !welcomed ? 'welcome' : 'sign-in')
  else if (kind === 'unlock') show('unlock')
  else if (kind === 'phrase') show('phrase')
  else show('2fa')
}
