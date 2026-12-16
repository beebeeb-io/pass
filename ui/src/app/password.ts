// Change password (frame 38): current, new (readable, copy, regenerate, eye, strength bar), repeat, sign out other devices.
// The key work is PassApi.changePassword (core, via wasm). Passwords live only in the three inputs; they are wiped on success,
// when the panel leaves the page (navigation, lock) and on pagehide. Nothing is logged or kept.
import type { Ctx } from './ctx.ts'
import { h, icon } from './dom.ts'
import { settingsRail } from './settings.ts'
import { toggleSwitch, editField } from './ui.ts'
import { readablePassword } from './pwtext.ts'
import { copyText } from './clipboard.ts'
import { DEFAULT_GEN } from '../pass.ts'
import { addCatalog, t } from '../i18n.ts'

addCatalog('en', {
  'password.title': 'Change password',
  'password.sub': 'Your vault is re-encrypted on this device. Beebeeb never sees either password.',
  'password.current': 'Current password',
  'password.new': 'New password',
  'password.repeat': 'Repeat new password',
  'password.show': 'Show',
  'password.hide': 'Hide',
  'password.copy': 'Copy',
  'password.regen': 'Generate a new password',
  'password.strength.0': 'Very weak',
  'password.strength.1': 'Weak',
  'password.strength.2': 'Fair',
  'password.strength.3': 'Strong',
  'password.strength.4': 'Very strong',
  'password.strength.line': '{word}, {bits} bits',
  'password.others': 'Sign out other devices',
  'password.others.sub': 'Other browsers and apps ask for the new password.',
  'password.go': 'Change password',
  'password.busy': 'Changing password\u2026',
  'password.cancel': 'Cancel',
  'password.offline': "You're offline. Changing the password needs a connection.",
  'password.err.currentEmpty': 'Enter your current password.',
  'password.err.wrong': "That isn't your current password. Nothing was changed.",
  'password.err.short': 'Use at least {n} characters.',
  'password.err.weak': 'That password is too easy to guess. Use a longer one.',
  'password.err.breached': 'This password appears in a known data breach. Choose another.',
  'password.err.same': 'The new password is the same as the current one.',
  'password.err.mismatch': "The two new passwords don't match.",
  'password.err.rate': 'Too many tries. Wait a minute, then try again.',
  'password.err.other': "The password wasn't changed. {why}",
  'password.done': 'Password changed. Your other devices need only the new password.',
  'password.done.device': "This device couldn't be registered again: {why}. Sign in again if Pass asks.",
  'account.signin': 'Sign-in',
  'account.changePassword': 'Change password',
  'account.changePasswordSub': 'Choose a new account password.',
})

/** What the Account pane shows once after a change: the line, and a notice when this device could not be registered again. */
let pending: { device?: string } | undefined
export const takePasswordNotice = (): { done: string; device?: string } | undefined => {
  const p = pending
  pending = undefined
  return p && { done: t('password.done'), ...(p.device ? { device: t('password.done.device', { why: p.device }) } : {}) }
}

const MIN_PASSWORD = 12
const raw = (e: unknown): string => (e instanceof Error ? e.message : String(e)).toLowerCase()

export function passwordPanel(ctx: Ctx): HTMLElement {
  const pass = ctx.pass
  const root = h('div', { class: 'panel set pw-page', 'data-view': 'section' })
  const body = h('div', { class: 'set-main pw-body' })
  const cur = h('input', { type: 'password', id: 'pw-cur', autocomplete: 'current-password', spellcheck: 'false', 'aria-label': t('password.current') }) as HTMLInputElement
  const nw = h('input', { type: 'password', id: 'pw-new', class: 'pw-mono', autocomplete: 'new-password', spellcheck: 'false', 'aria-label': t('password.new') }) as HTMLInputElement
  const rep = h('input', { type: 'password', id: 'pw-rep', autocomplete: 'new-password', spellcheck: 'false', 'aria-label': t('password.repeat') }) as HTMLInputElement
  const min = (() => { try { return pass.signUpMinLength?.() ?? MIN_PASSWORD } catch { return MIN_PASSWORD } })()

  const err = () => h('div', { class: 'error pw-err', role: 'alert', hidden: true })
  const errCur = err(), errNew = err(), errRep = err(), errForm = err()
  const setErr = (box: HTMLElement, wrap: HTMLElement | undefined, m?: string) => {
    box.textContent = m ?? ''; box.hidden = !m
    wrap?.classList.toggle('bad', !!m)
  }

  const eye = (input: HTMLInputElement, label: string, after?: () => void) => {
    const b = h('button', { class: 'cf-btn cf-eye', type: 'button', title: t('password.show'), 'aria-label': t('password.show') + ' ' + label, 'aria-pressed': 'false' }, icon('eye', 17)) as HTMLButtonElement
    b.addEventListener('click', (e) => {
      e.stopPropagation()
      const on = input.type === 'password'
      input.type = on ? 'text' : 'password'
      b.setAttribute('aria-pressed', String(on)); b.title = t(on ? 'password.hide' : 'password.show')
      b.setAttribute('aria-label', t(on ? 'password.hide' : 'password.show') + ' ' + label)
      b.replaceChildren(icon(on ? 'eye-off' : 'eye', 17))
      after?.()
    })
    return b
  }

  // The new password, readable when shown: the input stays for typing, a copy of its text drawn with digits and symbols coloured sits on it.
  const read = h('span', { class: 'pw-read', 'aria-hidden': 'true' })
  const paintRead = () => {
    const on = nw.type === 'text'
    read.hidden = !on
    nw.classList.toggle('pw-clear', on)
    read.replaceChildren(...(on ? [readablePassword(nw.value)] : []))
  }
  const copyBtn = h('button', { class: 'cf-btn', type: 'button', title: t('password.copy'), 'aria-label': t('password.copy') + ' ' + t('password.new'), hidden: true,
    onclick: (e: Event) => { e.stopPropagation(); if (nw.value) void copyText(pass, nw.value, t('password.new')).catch(() => undefined) } }, icon('copy', 17))
  const regen = h('button', { class: 'cf-btn pw-regen', type: 'button', title: t('password.regen'), 'aria-label': t('password.regen'),
    onclick: async (e: Event) => {
      e.stopPropagation()
      try {
        const v = await pass.generate(DEFAULT_GEN)
        nw.value = v; rep.value = v
        nw.type = 'text'; eyeNew.setAttribute('aria-pressed', 'true'); eyeNew.title = t('password.hide'); eyeNew.replaceChildren(icon('eye-off', 17))
        eyeNew.setAttribute('aria-label', t('password.hide') + ' ' + t('password.new'))
        setErr(errNew, fNew); setErr(errRep, fRep)
        onNew()
      } catch (x) { setErr(errForm, undefined, t('password.err.other', { why: ctx.fail(x) })) }
    } }, icon('refresh', 17))
  const eyeNew: HTMLButtonElement = eye(nw, t('password.new'), paintRead)
  const fCur = editField({ icon: 'lock', label: t('password.current'), input: cur, actions: [eye(cur, t('password.current'))] })
  const fNew = editField({ icon: 'key', label: t('password.new'), input: nw, actions: [copyBtn, regen, eyeNew] })
  fNew.querySelector('.col')?.append(read)
  const fRep = editField({ icon: 'shield', label: t('password.repeat'), input: rep })

  // Strength bar: five segments from core's score.
  const bar = h('div', { class: 'pw-bar', 'data-v': '-1', role: 'status' }, h('div', { class: 'pw-segs' }, h('i'), h('i'), h('i'), h('i'), h('i')), h('div', { class: 'pw-line' }))
  const line = bar.querySelector('.pw-line') as HTMLElement
  let seq = 0
  const paintBar = (v: string) => {
    const mine = ++seq
    if (!v) { bar.dataset.v = '-1'; line.textContent = ''; return }
    void pass.strength(v).then((s) => {
      if (mine !== seq) return
      const score = Math.max(0, Math.min(4, Math.round(s.score)))
      bar.dataset.v = String(score)
      line.textContent = t('password.strength.line', { word: t('password.strength.' + score), bits: Math.round(s.bits) })
    }).catch(() => { if (mine === seq) { bar.dataset.v = '-1'; line.textContent = '' } })
  }
  const onNew = () => { copyBtn.hidden = !nw.value; paintRead(); paintBar(nw.value) }
  nw.addEventListener('input', () => { setErr(errNew, fNew); onNew() })
  cur.addEventListener('input', () => setErr(errCur, fCur))
  rep.addEventListener('input', () => setErr(errRep, fRep))

  let others = true
  const sw = toggleSwitch({ label: t('password.others'), checked: true, onChange: (v) => { others = v } })
  const card = h('div', { class: 'pw-others' }, h('div', { class: 'txt' }, h('span', { class: 't' }, t('password.others')), h('span', { class: 's' }, t('password.others.sub'))), sw)
  sw.id = 'pw-others'
  card.addEventListener('click', (e) => { if (e.target !== sw) sw.click() })

  const leave = () => ctx.go({ k: 'account', tab: 'account' })
  const go = h('button', { class: 'primary pw-go', type: 'submit' }, t('password.go')) as HTMLButtonElement
  const cancel = h('button', { class: 'pw-cancel', type: 'button', onclick: leave }, t('password.cancel'))
  const offlineNote = h('div', { class: 'pw-offline', role: 'status', hidden: true }, t('password.offline'))
  const form = h('form', { class: 'pw-form', novalidate: true }, fCur, errCur, fNew, errNew, bar, fRep, errRep, card, errForm,
    h('div', { class: 'pw-actions' }, go, cancel), offlineNote) as HTMLFormElement

  let busy = false, offline = false
  const sync = () => { go.disabled = busy || offline; go.setAttribute('aria-busy', String(busy)); go.textContent = busy ? t('password.busy') : t('password.go'); offlineNote.hidden = !offline }
  const setOnline = (on: boolean) => { offline = !on; sync() }
  void Promise.resolve(pass.online()).then(setOnline).catch(() => undefined)
  const onOn = () => setOnline(true), onOff = () => setOnline(false)

  const wipe = () => { cur.value = ''; nw.value = ''; rep.value = ''; read.replaceChildren(); paintBar('') }
  let timer: ReturnType<typeof setInterval> | undefined
  const stop = () => {
    wipe()
    clearInterval(timer)
    window.removeEventListener('online', onOn); window.removeEventListener('offline', onOff); window.removeEventListener('pagehide', stop)
  }
  window.addEventListener('online', onOn); window.addEventListener('offline', onOff); window.addEventListener('pagehide', stop)
  // The shell drops this panel on navigation and on lock: when it is no longer on the page, the fields are wiped.
  timer = setInterval(() => { if (!root.isConnected) stop() }, 300)

  const classify = (e: unknown) => {
    const r = raw(e)
    if (/rate_?limit|too many|429/.test(r)) setErr(errCur, fCur, t('password.err.rate'))
    else if (/wrong_password|wrong password|invalid_credentials|incorrect/.test(r)) setErr(errCur, fCur, t('password.err.wrong'))
    else if (/same_password|same as/.test(r)) setErr(errNew, fNew, t('password.err.same'))
    else if (/breach/.test(r)) setErr(errNew, fNew, t('password.err.breached'))
    else if (/short|min_?len/.test(r)) setErr(errNew, fNew, t('password.err.short', { n: min }))
    else if (/weak/.test(r)) setErr(errNew, fNew, t('password.err.weak'))
    else setErr(errForm, undefined, t('password.err.other', { why: ctx.fail(e) }))
  }

  const submit = async () => {
    if (busy || offline) return
    for (const [b, w] of [[errCur, fCur], [errNew, fNew], [errRep, fRep]] as const) setErr(b, w)
    setErr(errForm, undefined)
    if (!cur.value) return void (setErr(errCur, fCur, t('password.err.currentEmpty')), cur.focus())
    if ([...nw.value].length < min) return void (setErr(errNew, fNew, t('password.err.short', { n: min })), nw.focus())
    if (nw.value === cur.value) return void (setErr(errNew, fNew, t('password.err.same')), nw.focus())
    if (nw.value !== rep.value) return void (setErr(errRep, fRep, t('password.err.mismatch')), rep.focus())
    if (!pass.changePassword) return void setErr(errForm, undefined, t('password.err.other', { why: '' }))
    busy = true; sync()
    try {
      await pass.changePassword(cur.value, nw.value, others)
    } catch (e) { busy = false; sync(); classify(e); return }
    busy = false
    const dev = (pass as unknown as { deviceError?: () => string | undefined | Promise<string | undefined> }).deviceError
    let device: string | undefined
    try { device = await dev?.call(pass) } catch { /* no notice */ }
    pending = device ? { device } : {}
    stop()
    leave()
  }
  form.addEventListener('submit', (ev) => { ev.preventDefault(); void submit() })

  root.append(settingsRail(ctx, 'autolock'), body)
  body.append(h('h1', {}, t('password.title')), h('p', { class: 'pw-sub' }, t('password.sub')), form)
  // shell.ts (not owned here) lays 'password' out as a list panel; the rail needs the whole window like the other settings panes.
  // Remove this once its modeOf names 'password'.
  queueMicrotask(() => root.closest('[data-mode]')?.setAttribute('data-mode', 'settings'))
  return root
}
