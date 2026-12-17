// Account: email and plan, sign-in and security (link out), devices and sessions, activity, delete account.
// Every key and server step goes through PassApi (wasm). No innerHTML, no inline style.
import type { ActivityEntry, SessionInfo } from '../pass.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon } from './dom.ts'
import { settingsRail } from './settings.ts'
import { callout, confirmDialog, pill } from './ui.ts'
import { fmtDate } from './format.ts'
import { t } from '../i18n.ts'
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
  const lockSet = (tab: 'autolock') => () => ctx.go({ k: 'settings', tab })
  const done = takePasswordNotice()
  body.replaceChildren(
    h('h1', {}, t('account.title')),
    ...(done ? [callout({ tone: 'ok', icon: 'check', body: done.done }), ...(done.device ? [callout({ tone: 'warn', icon: 'alert', body: done.device })] : [])] : []),
    h('div', { class: 'group acc-profile' }, avatar, h('div', { class: 'txt' }, email, h('span', { class: 's' }, t('account.signedIn')))),
    // Frame 55: one card with the account facts. The API has no display name, so the email leads; the plan opens on app.beebeeb.io.
    h('div', { class: 'group' }, out(ctx, t('account.plan'), undefined, t('account.planHint'), '/settings/billing'), h('div', { class: 'row acc-static' }, txt(t('account.email'), t('account.emailSub')), emailVal, emailCopy)),
    ...grp(t('account.signin'),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'password' }) }, icon('lock', 18), txt(t('account.changePassword'), t('account.changePasswordSub')), icon('chevron-right', 16))),
    ...grp(t('account.recovery'),
      h('div', { class: 'row acc-static' }, icon('key', 18), txt(t('account.phrase'), t('account.phraseSub')))),
    h('p', { class: 'note' }, t('account.phraseNote')),
    ...grp(t('account.pass'),
      h('button', { class: 'row', type: 'button', onclick: lockSet('autolock') }, icon('clock', 18), txt(t('account.autolock')), icon('chevron-right', 16)),
      h('button', { class: 'row', type: 'button', onclick: lockSet('autolock') }, icon('eye', 18), txt(t('account.ask')), icon('chevron-right', 16))),
    // Devices, account activity, sign out and delete live on the Security tab; nothing else led there (61: the panes were unreachable).
    ...grp(t('account.security.title'), h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'security' }) }, icon('key', 18), txt(t('account.security.devicesRow')), icon('chevron-right', 16))),
    // Frame 55 ends the pane with Sign out; it asks first, as on the Security tab.
    h('div', { class: 'acc-actions start' }, h('button', { class: 'acc-signout', type: 'button', onclick: () => {
      void confirmDialog({ title: t('account.devices.confirmThis'), body: t('account.devices.confirmThisBody'), confirm: t('account.devices.this'), cancel: t('account.devices.cancel'), danger: true })
        .then((ok) => { if (ok) void (async () => { try { await ctx.pass.signOut() } catch { /* wiped locally either way */ } await ctx.render() })() })
    } }, icon('log-out', 16), ' ', t('account.security.signoutPass'))))
}

function viewSecurity(ctx: Ctx, body: HTMLElement) {
  const signOut = async () => {
    try { await ctx.pass.signOut() } catch { /* wiped locally either way */ }
    await ctx.render()
  }
  body.replaceChildren(
    h('h1', {}, t('account.security.title')),
    ...grp(t('account.security.signin'),
      out(ctx, t('account.security.password')), out(ctx, t('account.security.twofa'), undefined, undefined, '/settings/security'),
      out(ctx, t('account.security.passkeys'), undefined, undefined, '/settings/security')),
    ...grp(t('account.security.devices'),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'devices' }) }, txt(t('account.security.devicesRow')), icon('chevron-right', 16)),
      h('button', { class: 'row', type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'activity' }) }, txt(t('account.activity.title')), icon('chevron-right', 16)),
      out(ctx, t('account.security.approve'))),
    ...grp(t('account.security.signout'),
      redRow(t('account.security.signoutPass'), () => {
        void confirmDialog({ title: t('account.devices.confirmThis'), body: t('account.devices.confirmThisBody'), confirm: t('account.devices.this'), cancel: t('account.devices.cancel'), danger: true })
          .then((ok) => { if (ok) void signOut() })
      }),
      redRow(t('account.security.signoutAll'), () => {
        void confirmDialog({ title: t('account.devices.confirmAll'), body: t('account.devices.confirmAllBody'), confirm: t('account.devices.all'), cancel: t('account.devices.cancel'), danger: true })
          .then((ok) => { if (ok) void signOut() })
      })),
    h('p', { class: 'note' }, t('account.security.signoutNote')),
    ...grp(t('account.security.delete'), redRow(t('account.delete.title'), () => ctx.go({ k: 'account', tab: 'delete' }))),
    h('p', { class: 'note' }, t('account.security.deleteNote')))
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

  const endHere = async () => { try { await ctx.pass.signOut() } catch { /* wiped locally either way */ } await ctx.render() }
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
        : h('button', { class: 'sm', type: 'button', onclick: () => { void confirm(t('account.devices.confirmOne', { name }), t('account.devices.confirmOneBody'), t('account.devices.signOut'),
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
      h('button', { type: 'button', onclick: () => { void confirm(t('account.devices.confirmOthers'), t('account.devices.confirmOthersBody'), t('account.devices.others'),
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

function viewDelete(ctx: Ctx, body: HTMLElement) {
  const goes = [['shield', 1], ['file', 2], ['users', 3], ['alert-circle', 4]] as const
  const step1 = () => body.replaceChildren(
    h('h1', {}, t('account.delete.title')), h('p', { class: 'acc-sub' }, t('account.delete.sub')),
    callout({ tone: 'bad', icon: 'alert', title: t('account.delete.nothing'), body: t('account.delete.nothingBody') }),
    h('div', { class: 't-label acc-gl' }, t('account.delete.whatGoes')),
    h('div', { class: 'acc-card' }, ...goes.map(([ic, n]) => h('div', { class: 'acc-row row2 acc-goes' },
      h('span', { class: 'tile' }, icon(ic, 16)), h('span', {}, t(`account.delete.goes${n}`))))),
    h('p', { class: 'note' }, t('account.delete.audit')),
    h('div', { class: 'acc-actions start' },
      h('button', { type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'security' }) }, t('account.devices.cancel')),
      h('button', { class: 'danger', type: 'button', onclick: step2 }, t('account.delete.continue'))))

  const step2 = () => {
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

  const step3 = (wrong = false) => {
    const pw = h('input', { type: 'password', id: 'acc-del-pw', autocomplete: 'current-password' }) as HTMLInputElement
    const err = h('div', { class: 'error', role: 'alert', hidden: !wrong }, t('account.delete.pwWrong'))
    const go = h('button', { class: 'danger', type: 'submit' }, t('account.delete.action')) as HTMLButtonElement
    const form = h('form', { class: 'acc-form' },
      h('label', { class: 'acc-label', for: 'acc-del-pw' }, t('account.delete.pwLabel')), pw, err,
      h('div', { class: 'acc-actions' }, h('button', { type: 'button', onclick: step2 }, t('account.delete.back')), go))
    form.addEventListener('submit', (ev) => {
      ev.preventDefault()
      if (!pw.value) return
      go.disabled = true; err.hidden = true
      void (async () => {
        let token: string
        try { token = await ctx.pass.stepUp(pw.value) } catch (e) {
          const m = msg(e)
          if (/invalid_credentials|wrong|password/i.test(m)) return step3(true)
          err.hidden = false; err.textContent = `${t('account.delete.failed')} ${ctx.fail(e)}`; go.disabled = false; return
        } finally { pw.value = '' }
        try { await ctx.pass.deleteAccount(token) } catch (e) {
          err.hidden = false; err.textContent = `${t('account.delete.failed')} ${ctx.fail(e)}`; go.disabled = false; return
        }
        try { await ctx.pass.signOut() } catch { /* the account is gone; the wipe is local */ }
        done()
      })()
    })
    body.replaceChildren(h('h1', {}, t('account.delete.pwTitle')), h('p', { class: 'acc-sub' }, t('account.delete.pwSub')), form)
    pw.focus()
  }

  const done = () => body.replaceChildren(
    h('h1', {}, t('account.delete.doneTitle')), h('p', { class: 'acc-sub', role: 'status' }, t('account.delete.doneBody')),
    h('div', { class: 'acc-actions start' }, h('button', { class: 'primary', type: 'button', onclick: () => { void ctx.render() } }, t('account.delete.done'))))

  step1()
}
