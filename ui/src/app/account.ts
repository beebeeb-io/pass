// Account: email and plan, sign-in and security (link out), devices and sessions, activity, delete account.
// Every key and server step goes through PassApi (wasm). No innerHTML, no inline style.
import type { ActivityEntry, SessionInfo } from '../pass.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon } from './dom.ts'
import { settingsRail } from './settings.ts'
import { callout, confirmDialog, pill } from './ui.ts'
import { askSignOut, signingOut } from './signout.ts'
import { openKeyEntry } from './key-entry.ts'
import { fmtDate } from './format.ts'
import { t } from '../i18n.ts'
import { tooMany, tooManyUntil } from '../rate-limit.ts'
import { copyText } from './clipboard.ts'
import { takePasswordNotice } from './password.ts'

type Tab = 'account' | 'security' | 'devices' | 'activity' | 'delete'

const ago = (ms: number): string => {
  const m = Math.max(0, Math.floor((Date.now() - ms) / 60000))
  if (m < 1) return t('account.time.now')
  if (m < 60) return t('account.time.min', { n: m })
  if (m < 1440) return t('account.time.hour', { n: Math.floor(m / 60) })
  return t('account.time.day', { n: Math.floor(m / 1440) })
}
const msg = (e: unknown): string => (e instanceof Error ? e.message : String(e))
const grp = (label: string, ...rows: Node[]) => [h('div', { class: 't-label acc-gl' }, label), h('div', { class: 'group' }, ...rows)]
const txt = (title: string, sub?: string) => h('div', { class: 'txt' }, h('span', { class: 't' }, title), ...(sub ? [h('span', { class: 's' }, sub)] : []))
/** A row that opens the Beebeeb account on app.beebeeb.io in a new tab: value + chevron. */
const out = (ctx: Ctx, title: string, value?: string, sub?: string, path = '') =>
  h('a', { class: 'row acc-out', href: ctx.opts.accountUrl + path, target: '_blank', rel: 'noopener noreferrer' }, txt(title, sub),
    ...(value ? [h('span', { class: 'acc-value' }, value)] : []), icon('chevron-right', 16))
const redRow = (title: string, run: () => void) =>
  h('button', { class: 'row acc-red', type: 'button', onclick: run }, txt(title), icon('chevron-right', 16))

export function accountPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const tab: Tab = panel && panel.k === 'account' ? panel.tab : 'account'
  const body = h('div', { class: 'set-main acc-body' })
  const root = h('div', { class: 'panel set acc', 'data-view': 'section' })
  const mback = h('button', { type: 'button', class: 'link set-mback', onclick: () => { root.dataset.view = 'list' } }, icon('back', 14), t('settings.sec.settings'))
  root.append(settingsRail(ctx, tab), body)
  const views: Record<Tab, () => void> = {
    account: () => viewAccount(ctx, body),
    security: () => viewSecurity(ctx, body),
    devices: () => viewDevices(ctx, body),
    activity: () => viewActivity(ctx, body),
    delete: () => viewDelete(ctx, body),
  }
  views[tab]()
  body.prepend(mback)
  return root
}

function viewAccount(ctx: Ctx, body: HTMLElement) {
  const email = h('div', { class: 't' }, '')
  const emailVal = h('span', { class: 'acc-value' }, '')
  const emailCopy = h('button', { class: 'acc-copy', type: 'button', title: t('password.copy'), 'aria-label': t('password.copy') + ' ' + t('account.email'),
    onclick: () => { if (emailVal.textContent) void copyText(ctx.pass, emailVal.textContent, t('account.email'), false).catch(() => undefined) } }, icon('copy', 16))
  const avatar = h('span', { class: 'avatar hue-e acc-avatar', 'aria-hidden': 'true' }, '')
  void ctx.pass.email().then((e) => { email.textContent = e; emailVal.textContent = e; avatar.textContent = (e[0] || '').toUpperCase() }).catch(() => {})
  // The API carries no display name and no verified flag for web, so neither is shown (the pill only when the API says so).
  const done = takePasswordNotice()
  body.replaceChildren(
    h('h1', {}, t('account.title')),
    ...(done ? [callout({ tone: 'ok', icon: 'check', body: done.done }), ...(done.device ? [callout({ tone: 'warn', icon: 'alert', body: done.device })] : [])] : []),
    h('div', { class: 'group acc-profile' }, avatar, h('div', { class: 'txt' }, email, h('span', { class: 's' }, t('account.signedIn')))),
    // Frame 55: one card with the account facts. The API has no display name, so the email leads; the plan opens on app.beebeeb.io.
    h('div', { class: 'group' }, out(ctx, t('account.plan'), undefined, t('account.planHint'), '/settings/billing'), h('div', { class: 'row acc-static' }, txt(t('account.email'), t('account.emailSub')), emailVal, emailCopy)),
    ...grp(t('account.signin'),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'password' }) }, icon('lock', 18), txt(t('account.changePassword'), t('account.changePasswordSub')), icon('chevron-right', 16)),
      // Devices, account activity, sign out and delete live on that page; nothing else led there (61: the panes were unreachable).
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'security' }) }, icon('shield', 18), txt(t('account.security.title'), t('account.security.sub')), icon('chevron-right', 16))),
    ...grp(t('account.recovery'),
      h('div', { class: 'row acc-static' }, icon('key', 18), txt(t('account.phrase'), t('account.phraseSub')))),
    h('p', { class: 'note' }, t('account.phraseNote')),
    ...grp(t('account.pass'),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'settings', tab: 'autolock' }) }, icon('clock', 18), txt(t('account.autolock')), icon('chevron-right', 16))),
    // Frame 55 ends the pane with Sign out; it asks first, as on the Sign-in and security page.
    h('div', { class: 'acc-actions start' }, h('button', { class: 'acc-signout', type: 'button', onclick: () => {
      void askSignOut(ctx.pass, (vaultId, itemId) => openKeyEntry(ctx, itemId, vaultId), ctx.opts.typingElsewhere?.()).then((ok) => { if (ok) void (async () => { try { await signingOut(() => ctx.pass.signOut()) } catch { /* wiped locally either way */ } await ctx.render() })() })
    } }, icon('log-out', 16), ' ', t('account.security.signoutPass'))))
}

function viewSecurity(ctx: Ctx, body: HTMLElement) {
  const signOut = async () => {
    try { await signingOut(() => ctx.pass.signOut()) } catch { /* wiped locally either way */ }
    await ctx.render()
  }
  body.replaceChildren(
    h('h1', {}, t('account.security.title')),
    ...grp(t('account.security.signin'),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'password' }) }, txt(t('account.security.password')), icon('chevron-right', 16)),
      out(ctx, t('account.security.twofa'), undefined, undefined, '/settings/security'),
      out(ctx, t('account.security.passkeys'), undefined, undefined, '/settings/security')),
    ...grp(t('account.security.devices'),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'devices' }) }, txt(t('account.security.devicesRow')), icon('chevron-right', 16)),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'activity' }) }, txt(t('account.activity.title')), icon('chevron-right', 16)),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'approve' }) }, txt(t('account.security.approve')), icon('chevron-right', 16))),
    ...grp(t('account.security.signout'),
      redRow(t('account.security.signoutPass'), () => {
        void askSignOut(ctx.pass, (vaultId, itemId) => openKeyEntry(ctx, itemId, vaultId), ctx.opts.typingElsewhere?.()).then((ok) => { if (ok) void signOut() })
      })),
    h('p', { class: 'note' }, t('account.security.signoutNote')),
    ...grp(t('account.security.delete'), redRow(t('account.delete.title'), () => ctx.go({ k: 'account', tab: 'delete' }))),
    h('p', { class: 'note' }, `${t('account.delete.promise')} ${t('account.delete.after')}`))
}

const DAY = 86400000
/** Glyph by client, read from the stored device name (browser + OS, or the app that signed in). */
const glyphOf = (name: string): string => {
  const n = name.toLowerCase()
  if (/cli|terminal|bash|shell/.test(n)) return 'terminal'
  if (/iphone|ipad|android|mobile/.test(n)) return 'smartphone'
  if (/mac|windows|linux|desktop|laptop/.test(n)) return 'laptop'
  return 'globe'
}

function viewDevices(ctx: Ctx, body: HTMLElement) {
  const list = h('div', { class: 'acc-card' }, h('div', { class: 'acc-row acc-sub', role: 'status' }, t('account.devices.loading')))
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const fail = (e: unknown) => { err.hidden = false; err.textContent = ctx.fail(e) }
  const unnamed = () => t('account.devices.unnamed')

  const confirm = async (title: string, text: string, action: string, run: () => Promise<void>) => {
    const ok = await confirmDialog({ title, body: text, confirm: action, cancel: t('account.devices.cancel'), danger: true })
    if (!ok) return
    err.hidden = true
    try { await run() } catch (e) { fail(e) }
  }

  const rowOf = (s: SessionInfo) => {
    const name = s.deviceName || unnamed()
    return h('div', { class: 'acc-row row2' },
      h('span', { class: 'tile' }, icon(glyphOf(name), 16)),
      h('div', { class: 'acc-col' }, h('b', {}, name), h('span', { class: 'acc-sub' }, t('account.devices.seen', { when: fmtDate(s.lastSeen) }))),
      s.current ? pill(t('account.devices.current'), 'ok', true)
        : h('button', { class: 'sm', type: 'button', onclick: () => { void confirm(t('account.devices.confirmOne', { name }), `${t('account.devices.confirmOneBody')} ${t('account.signOut.needThat')}`, t('account.devices.signOut'),
            async () => { await ctx.pass.revokeSession(s.id); await load() }) } }, t('account.devices.signOut')))
  }

  const load = async () => {
    try {
      const rows = await ctx.pass.sessions()
      rows.sort((a, b) => Number(b.current) - Number(a.current) || b.lastSeen - a.lastSeen)
      const old = rows.filter((r) => !r.current && Date.now() - r.lastSeen > 30 * DAY)
      const recent = rows.filter((r) => !old.includes(r))
      const olderRows = old.map(rowOf)
      for (const r of olderRows) r.hidden = true
      const kids: Node[] = recent.map(rowOf)
      if (olderRows.length) {
        const show = h('button', { class: 'link acc-older', type: 'button' }, t('account.devices.older', { n: olderRows.length })) as HTMLButtonElement
        show.addEventListener('click', () => { for (const r of olderRows) r.hidden = false; show.remove() })
        kids.push(...olderRows, h('div', { class: 'acc-row acc-more' }, show))
      }
      list.replaceChildren(...(kids.length ? kids : [h('div', { class: 'acc-row acc-sub' }, t('account.devices.empty'))]))
    } catch (e) { list.replaceChildren(h('div', { class: 'acc-row error', role: 'alert' }, `${t('account.devices.failed')} ${ctx.fail(e)}`)) }
  }
  void load()

  body.replaceChildren(
    h('h1', {}, t('account.devices.title')), h('p', { class: 'acc-sub' }, t('account.devices.sub')),
    h('button', { class: 'sm signin-new', type: 'button', onclick: () => ctx.go({ k: 'approve' }) }, icon('smartphone', 15), ' ', t('link.newDevice')), list, err,
    h('div', { class: 'acc-actions start' },
      h('button', { type: 'button', onclick: () => { void confirm(t('account.devices.confirmOthers'), `${t('account.devices.confirmOthersBody')} ${t('account.signOut.needThose')}`, t('account.devices.others'),
        async () => { await ctx.pass.revokeOthers(); await load() }) } }, t('account.devices.others'))))
}

function viewActivity(ctx: Ctx, body: HTMLElement) {
  const list = h('div', { class: 'acc-card' })
  const more = h('button', { type: 'button', hidden: true }, t('account.activity.more')) as HTMLButtonElement
  const status = h('p', { class: 'acc-sub', role: 'status' }, t('account.activity.loading'))
  const empty = h('div', { class: 'acc-card acc-empty', hidden: true }, t('account.activity.empty'))
  let next: string | undefined
  let shown = 0
  const label = (e: ActivityEntry) => {
    const kind = e.kind.replace(/^[a-z_]+\./, '')
    const k = `account.activity.${kind}`
    const s = t(k)
    if (s !== k) return s
    const words = kind.replace(/[_.]/g, ' ')
    return words.charAt(0).toUpperCase() + words.slice(1)
  }
  const load = async () => {
    more.disabled = true
    try {
      const p = await ctx.pass.activity(next)
      next = p.next
      shown += p.entries.length
      list.append(...p.entries.map((e) => h('div', { class: 'acc-row row2' },
        h('span', { class: 'tile' }, icon('history', 16)),
        h('div', { class: 'acc-col' }, h('b', {}, label(e)), h('span', { class: 'acc-sub' }, [e.detail, e.ip].filter(Boolean).join(' · ') || ' ')),
        h('span', { class: 'acc-sub acc-when' }, ago(e.at)))))
      status.textContent = ''
      empty.hidden = !!shown
      list.hidden = !shown
      more.hidden = !next
    } catch (e) { status.textContent = `${t('account.activity.failed')} ${ctx.fail(e)}`; status.setAttribute('role', 'alert') }
    more.disabled = false
  }
  more.addEventListener('click', () => { void load() })
  list.hidden = true
  void load()
  body.replaceChildren(h('h1', {}, t('account.activity.title')), h('p', { class: 'acc-sub' }, t('account.activity.sub')), list, empty, status, more)
}

/** Why the server (or the way to it) refused a deletion step. The codes are core's; the server's own text is never matched. */
type DeleteWhy = 'code' | 'wrongCode' | 'renewal' | 'renewalGoogle' | 'apple' | 'google' | 'subscription' | 'recent' | 'scheduled' | 'mail' | 'wrong' | 'rate' | 'offline' | 'other'
const DELETE_CODES: Record<string, DeleteWhy> = {
  second_factor_required: 'code', invalid_totp_code: 'wrongCode', store_renewal_unconfirmed: 'renewal', store_renewal_unconfirmed_google: 'renewalGoogle',
  managed_by_apple: 'apple', managed_by_google: 'google', delete_subscription_active: 'subscription',
  delete_request_rate_limited: 'recent', delete_already_scheduled: 'scheduled', delete_email_failed: 'mail',
  invalid_credentials: 'wrong', wrong_password: 'wrong', rate_limited: 'rate', offline_read_only: 'offline',
}
export function deleteWhy(e: unknown): DeleteWhy {
  const m = msg(e).trim()
  const code = /^(?:auth:\s*)?([a-z_]+)(?:\s*\(.*\))?$/.exec(m)?.[1]
  if (code && Object.hasOwn(DELETE_CODES, code)) return DELETE_CODES[code]!
  if (/^http 429\b/i.test(m)) return 'rate'
  if (/^network\b|failed to fetch|networkerror|load failed/i.test(m)) return 'offline'
  if (/^http 403\b.*confirmation_required/is.test(m)) return 'wrong' // the confirm token ran out
  return 'other'
}

/** Where a plan billed by a store is cancelled: Apple's subscriptions page or Google Play's. */
export const renewalUrl = (store: 'apple' | 'google'): string =>
  store === 'google' ? 'https://play.google.com/store/account/subscriptions' : 'https://apps.apple.com/account/subscriptions'

/** The server only emails a link: nothing is deleted and nobody is signed out here. */
function viewDelete(ctx: Ctx, body: HTMLElement) {
  const goes = [['shield', 1], ['users', 5], ['file', 2], ['users', 3], ['laptop', 4]] as const
  const toSecurity = () => ctx.go({ k: 'account', tab: 'security' })

  // The confirm token works once, so every try needs a new one, made from the password. It is kept here only while a try or
  // the code step needs it, and dropped on success, Back, leaving the page and lock (both take this panel off the page).
  let secret = ''
  // Apple bills the plan and the person may go on: that refusal uses nothing up, so "I know, go on" sends the same token and code.
  let unused: { token: string; code?: string } | undefined
  let renewalKnown = false // the person pressed "I know, go on"; for this one delete only
  let timer: ReturnType<typeof setInterval> | undefined
  const forget = () => { secret = ''; unused = undefined; clearInterval(timer); window.removeEventListener('pagehide', forget) }
  const hold = (pw: string) => {
    forget()
    secret = pw
    timer = setInterval(() => { if (!body.isConnected) forget() }, 300)
    window.addEventListener('pagehide', forget)
  }
  const here = () => body.isConnected && !!secret

  let limit = '' // the "too many tries" sentence of the last refusal, with its time
  const refusal = (e: unknown): DeleteWhy => {
    const why = deleteWhy(e)
    if (why === 'rate') limit = tooMany(e) ?? tooManyUntil()
    return why
  }
  /** A session that was ended elsewhere is refused with the same code as a wrong password. A signed-in read tells them apart:
   *  its 401 locks this vault, and the lock screen says that the session ended. */
  const sessionOver = async (): Promise<boolean> => {
    try { await ctx.pass.vaults(); return false } catch { /* the state tells whether the session is gone or only the network */ }
    if ((await ctx.pass.state().catch(() => 'unlocked')) === 'unlocked') return false
    if (body.isConnected) await ctx.render()
    return true
  }
  let backupSent = false // the last try sent a backup code to the server, which uses it up before it emails the link
  /** One try: a fresh confirm token (or the one a renewal refusal left unused), then the request. Undefined = no answer to show: the person left, the vault locked, or the
   *  held password was dropped meanwhile. */
  const request = async (code?: string): Promise<DeleteWhy | 'sent' | undefined> => {
    backupSent = false
    if (!here()) return undefined
    const again = unused
    unused = undefined
    let token = again?.token ?? ''
    if (!token) {
      try { token = await ctx.pass.stepUp(secret) } catch (e) {
        const why = refusal(e)
        if (why === 'wrong' && here() && (await sessionOver())) return undefined
        return here() ? why : undefined
      }
      if (!here()) return undefined
    }
    backupSent = code?.replace(/\D/g, '').length === 8
    try { await ctx.pass.deleteAccount(token, code, renewalKnown) } catch (e) {
      const why = refusal(e)
      if ((why === 'renewal' || why === 'renewalGoogle') && here()) unused = { token, ...(code ? { code } : {}) }
      if (why === 'wrong' && again) { forget(); return undefined } // the token ran out meanwhile: `follow` asks the password again
      return !here() ? undefined : why === 'wrong' ? 'other' : why // the password was already right
    }
    return body.isConnected ? 'sent' : undefined
  }
  /** Shows the step that belongs to the answer, or hands its sentence to `fail` for the step on screen. */
  const follow = (why: DeleteWhy | 'sent' | undefined, fail: (text: string, field: boolean) => void) => {
    if (!why) {
      if (body.isConnected && !secret) step3() // the password is gone (the page left and came back, or the token ran out), so ask for it again
      return
    }
    if (why === 'sent') { forget(); return emailed() }
    if (why === 'code') return stepCode()
    if (why === 'renewal') return stepRenewal('apple')
    if (why === 'renewalGoogle') return stepRenewal('google')
    if (why === 'apple' || why === 'google' || why === 'subscription') return stepPlan(why)
    if (why === 'wrong') { forget(); return step3(true) }
    const used = backupSent && (why === 'mail' || why === 'offline' || why === 'other') ? ' ' + t('account.delete.err.backupUsed') : ''
    fail(t(`account.delete.err.${why}`, { limit }) + used, why === 'wrongCode')
  }

  const step1 = () => { renewalKnown = false; body.replaceChildren(
    h('h1', {}, t('account.delete.title')), h('p', { class: 'acc-sub' }, t('account.delete.promise')),
    callout({ tone: 'bad', icon: 'alert', body: t('account.delete.after') }),
    h('div', { class: 't-label acc-gl' }, t('account.delete.whatGoes')),
    h('div', { class: 'acc-card' }, ...goes.map(([ic, n]) => h('div', { class: 'acc-row row2 acc-goes' },
      h('span', { class: 'tile' }, icon(ic, 16)), h('span', {}, t(`account.delete.goes${n}`))))),
    h('p', { class: 'note' }, t('account.delete.audit')),
    h('div', { class: 'acc-actions start' },
      h('button', { type: 'button', onclick: toSecurity }, t('account.devices.cancel')),
      h('button', { class: 'danger', type: 'button', onclick: step2 }, t('account.delete.continue')))) }

  const step2 = () => {
    forget()
    const word = h('input', { type: 'text', id: 'acc-del-word', autocomplete: 'off', spellcheck: 'false', autocapitalize: 'off' }) as HTMLInputElement
    const ok = h('input', { type: 'checkbox', id: 'acc-del-ok' }) as HTMLInputElement
    const go = h('button', { class: 'danger', type: 'button', disabled: true, onclick: () => step3() }, t('account.delete.action')) as HTMLButtonElement
    const sync = () => { go.disabled = !(word.value === t('account.delete.word') && ok.checked) }
    word.addEventListener('input', sync); ok.addEventListener('change', sync)
    body.replaceChildren(
      h('h1', {}, t('account.delete.typeTitle')), h('p', { class: 'acc-sub' }, t('account.delete.typeSub')),
      h('label', { class: 'acc-label', for: 'acc-del-word' }, t('account.delete.typeLabel')), word,
      h('label', { class: 'acc-check', for: 'acc-del-ok' }, ok, t('account.delete.understand')),
      h('div', { class: 'acc-actions' }, h('button', { type: 'button', onclick: step1 }, t('account.delete.back')), go))
    word.focus()
  }

  /** The password and the code step: one field, its error, Back and Delete account. `run` starts the try, or undefined when the field is empty. */
  const fieldStep = (o: { title: string; sub: string[]; label: string; input: HTMLInputElement; error?: string; back: () => void; run: () => ReturnType<typeof request> | undefined }) => {
    const err = h('div', { class: 'error', id: `${o.input.id}-err`, role: 'alert', hidden: true })
    const setErr = (text?: string, field = false) => {
      err.textContent = text ?? ''; err.hidden = !text
      if (text && field) { o.input.setAttribute('aria-invalid', 'true'); o.input.setAttribute('aria-describedby', err.id) }
      else { o.input.removeAttribute('aria-invalid'); o.input.removeAttribute('aria-describedby') }
    }
    const back = h('button', { type: 'button', onclick: o.back }, t('account.delete.back')) as HTMLButtonElement
    const go = h('button', { class: 'danger', type: 'submit' }, t('account.delete.action')) as HTMLButtonElement
    const form = h('form', { class: 'acc-form', novalidate: true }, h('label', { class: 'acc-label', for: o.input.id }, o.label), o.input, err,
      h('div', { class: 'acc-actions' }, back, go))
    let busy = false
    const setBusy = (on: boolean) => { busy = on; go.disabled = on; back.disabled = on; go.setAttribute('aria-busy', String(on)) }
    form.addEventListener('submit', (ev) => {
      ev.preventDefault()
      if (busy) return
      const run = o.run()
      if (!run) return o.input.focus()
      setBusy(true); setErr()
      void run.then((why) => follow(why, (text, field) => { setBusy(false); setErr(text, field); o.input.focus() }))
    })
    body.replaceChildren(h('h1', {}, o.title), ...o.sub.map((s) => h('p', { class: 'acc-sub' }, s)), form)
    setErr(o.error, true)
    o.input.focus()
  }

  const step3 = (wrong = false) => {
    const pw = h('input', { type: 'password', id: 'acc-del-pw', autocomplete: 'current-password' }) as HTMLInputElement
    fieldStep({
      title: t('account.delete.pwTitle'), sub: [t('account.delete.pwSub'), t('account.delete.promise')], label: t('account.delete.pwLabel'), input: pw,
      ...(wrong ? { error: t('account.delete.pwWrong') } : {}), back: step2,
      run: () => {
        if (!pw.value) return undefined
        hold(pw.value); pw.value = ''
        // After a refusal that stays on this step the password is typed again, so it is not kept.
        return request().then((why) => { if (why !== 'code' && why !== 'renewal' && why !== 'renewalGoogle' && why !== 'apple' && why !== 'google' && why !== 'subscription') forget(); return why })
      },
    })
  }

  // One field for both codes: the authenticator's six digits, or a backup code.
  const stepCode = () => {
    const code = h('input', { type: 'text', id: 'acc-del-code', autocomplete: 'one-time-code', inputmode: 'numeric', maxlength: 16, spellcheck: 'false', autocapitalize: 'off' }) as HTMLInputElement
    fieldStep({
      title: t('account.delete.codeTitle'), sub: [t('account.delete.codeSub')], label: t('account.delete.codeLabel'), input: code, back: () => { forget(); step3() },
      run: () => {
        const v = code.value.replace(/\s+/g, '')
        if (!v) return undefined
        code.value = ''
        return request(v)
      },
    })
  }

  // The server refuses while a plan would go on billing. Continue asks again with the same password.
  const stepPlan = (why: 'apple' | 'google' | 'subscription') => {
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    const cancel = h('button', { type: 'button', onclick: () => { forget(); toSecurity() } }, t('account.devices.cancel'))
    const go = h('button', { class: 'primary', type: 'button', onclick: () => {
      go.disabled = true; err.hidden = true
      const say = (text: string) => { go.disabled = false; err.textContent = text; err.hidden = false; go.focus() }
      void request().then((w) => (w === why ? say(t('account.delete.err.subscription')) : follow(w, say)))
    } }, t('account.delete.continue')) as HTMLButtonElement
    body.replaceChildren(
      h('h1', {}, t('account.delete.planTitle')), h('p', { class: 'acc-sub', role: 'status' }, t(why === 'apple' ? 'account.delete.planApple' : why === 'google' ? 'account.delete.planGoogle' : 'account.delete.planWeb')),
      ...(why === 'apple' || why === 'google' ? [] : [h('div', { class: 'group' }, out(ctx, t('account.plan'), undefined, undefined, '/settings/billing'))]),
      err, h('div', { class: 'acc-actions start' }, cancel, go))
    go.focus()
  }

  // Apple or Google Play bills the plan and deleting the account does not stop that: the person is told once and can go on.
  const stepRenewal = (store: 'apple' | 'google') => {
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    const cancel = h('button', { type: 'button', onclick: () => { forget(); toSecurity() } }, t('account.devices.cancel'))
    const go = h('button', { class: 'danger', type: 'button', onclick: () => {
      go.disabled = true; err.hidden = true
      renewalKnown = true
      void request(unused?.code).then((w) => follow(w, (text) => { go.disabled = false; err.textContent = text; err.hidden = false; go.focus() }))
    } }, t('account.delete.renewGo')) as HTMLButtonElement
    body.replaceChildren(
      h('h1', {}, t('account.delete.renewTitle')), h('p', { class: 'acc-sub', role: 'status' }, t(store === 'google' ? 'account.delete.renewBodyGoogle' : 'account.delete.renewBody')),
      h('div', { class: 'group' }, h('a', { class: 'row acc-out', href: renewalUrl(store), target: '_blank', rel: 'noopener noreferrer' },
        txt(t(store === 'google' ? 'account.delete.renewLinkGoogle' : 'account.delete.renewLink')), icon('chevron-right', 16))),
      err, h('div', { class: 'acc-actions start' }, cancel, go))
    cancel.focus()
  }

  const emailed = () => {
    const ok = h('button', { class: 'primary', type: 'button', onclick: toSecurity }, t('account.delete.done'))
    body.replaceChildren(
      h('h1', {}, t('account.delete.doneTitle')), h('p', { class: 'acc-sub', role: 'status' }, t('account.delete.doneBody')),
      h('div', { class: 'acc-actions start' }, ok))
    ok.focus()
  }

  step1()
}
