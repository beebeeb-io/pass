// Account: email and plan, sign-in and security (link out), devices and sessions, activity, delete account.
// Every key and server step goes through PassApi (wasm). No innerHTML, no inline style.
import type { ActivityEntry, SessionInfo } from '../pass.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon } from './dom.ts'
import { t } from '../i18n.ts'

type Tab = 'account' | 'security' | 'devices' | 'activity' | 'delete'
const TABS: Tab[] = ['account', 'security', 'devices', 'activity', 'delete']

const ago = (ms: number): string => {
  const m = Math.max(0, Math.floor((Date.now() - ms) / 60000))
  if (m < 1) return t('account.time.now')
  if (m < 60) return t('account.time.min', { n: m })
  if (m < 1440) return t('account.time.hour', { n: Math.floor(m / 60) })
  return t('account.time.day', { n: Math.floor(m / 1440) })
}
const msg = (e: unknown): string => (e instanceof Error ? e.message : String(e))
const link = (href: string, text: string) => h('a', { class: 'acc-link', href, target: '_blank', rel: 'noopener noreferrer' }, text, icon('back', 12))

export function accountPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const tab: Tab = panel && panel.k === 'account' ? panel.tab : 'account'
  const body = h('div', { class: 'acc-body' })
  const nav = h('div', { class: 'acc-tabs', role: 'tablist', 'aria-label': t('account.tabs') },
    ...TABS.map((k) => h('button', { class: 'acc-tab' + (k === tab ? ' on' : ''), type: 'button', role: 'tab', 'aria-selected': String(k === tab),
      onclick: () => ctx.go({ k: 'account', tab: k }) }, t(`account.tab.${k}`))))
  const root = h('section', { class: 'acc' }, nav, body)
  const views: Record<Tab, () => void> = {
    account: () => viewAccount(ctx, body),
    security: () => viewSecurity(ctx, body),
    devices: () => viewDevices(ctx, body),
    activity: () => viewActivity(ctx, body),
    delete: () => viewDelete(ctx, body),
  }
  views[tab]()
  return root
}

function viewAccount(ctx: Ctx, body: HTMLElement) {
  const email = h('div', { class: 'acc-val' }, '')
  void ctx.pass.email().then((e) => { email.textContent = e }).catch(() => {})
  body.replaceChildren(
    h('h1', {}, t('account.title')),
    h('div', { class: 'acc-card' },
      h('div', { class: 'acc-row' }, h('div', { class: 'acc-col' }, h('b', {}, t('account.email')), h('span', { class: 'acc-sub' }, t('account.emailHint'))), email),
      h('div', { class: 'acc-row' }, h('div', { class: 'acc-col' }, h('b', {}, t('account.plan')), h('span', { class: 'acc-sub' }, t('account.planHint'))),
        link(ctx.opts.accountUrl, t('account.planLink')))))
}

function viewSecurity(ctx: Ctx, body: HTMLElement) {
  body.replaceChildren(
    h('h1', {}, t('account.security.title')),
    h('p', { class: 'acc-sub' }, t('account.security.sub')),
    h('div', { class: 'acc-card' },
      h('div', { class: 'acc-row' }, h('div', { class: 'acc-col' }, h('b', {}, t('account.security.password')), h('span', { class: 'acc-sub' }, t('account.security.passwordHint'))),
        link(ctx.opts.accountUrl, t('account.security.open'))),
      h('div', { class: 'acc-row' }, h('div', { class: 'acc-col' }, h('b', {}, t('account.security.twofa')), h('span', { class: 'acc-sub' }, t('account.security.twofaHint'))),
        link(ctx.opts.accountUrl, t('account.security.open')))))
}

function viewDevices(ctx: Ctx, body: HTMLElement) {
  const list = h('div', { class: 'acc-card' }, h('div', { class: 'acc-row acc-sub', role: 'status' }, t('account.devices.loading')))
  const confirmBox = h('div', { class: 'acc-confirm-host' })
  const err = h('div', { class: 'error', role: 'alert', hidden: true })
  const fail = (e: unknown) => { err.hidden = false; err.textContent = ctx.fail(e) }

  const endHere = async () => { try { await ctx.pass.signOut() } catch { /* wiped locally either way */ } await ctx.render() }
  const confirm = (title: string, text: string, action: string, run: () => Promise<void>) => {
    const go = h('button', { class: 'danger', type: 'button' }, action) as HTMLButtonElement
    go.addEventListener('click', () => { go.disabled = true; err.hidden = true; run().catch((e) => { go.disabled = false; fail(e) }) })
    confirmBox.replaceChildren(h('div', { class: 'acc-confirm', role: 'alertdialog', 'aria-label': title },
      h('b', {}, title), h('p', { class: 'acc-sub' }, text),
      h('div', { class: 'acc-actions' }, h('button', { type: 'button', onclick: () => confirmBox.replaceChildren() }, t('account.devices.cancel')), go)))
    go.focus()
  }

  const rowOf = (s: SessionInfo) => h('div', { class: 'acc-row' },
    h('div', { class: 'acc-col' }, h('b', {}, s.deviceName || t('account.devices.unnamed')), h('span', { class: 'acc-sub' }, ago(s.lastSeen))),
    s.current ? h('span', { class: 'acc-pill' }, t('account.devices.current'))
      : h('button', { class: 'acc-quiet', type: 'button', onclick: () => confirm(t('account.devices.confirmOne', { name: s.deviceName || t('account.devices.unnamed') }),
          t('account.devices.confirmOneBody'), t('account.devices.signOut'), async () => { await ctx.pass.revokeSession(s.id); confirmBox.replaceChildren(); await load() }) },
        t('account.devices.signOut')))

  const load = async () => {
    try {
      const rows = await ctx.pass.sessions()
      rows.sort((a, b) => Number(b.current) - Number(a.current) || b.lastSeen - a.lastSeen)
      list.replaceChildren(...(rows.length ? rows.map(rowOf) : [h('div', { class: 'acc-row acc-sub' }, t('account.devices.empty'))]))
    } catch (e) { list.replaceChildren(h('div', { class: 'acc-row error', role: 'alert' }, `${t('account.devices.failed')} ${ctx.fail(e)}`)) }
  }
  void load()

  body.replaceChildren(
    h('h1', {}, t('account.devices.title')), h('p', { class: 'acc-sub' }, t('account.devices.sub')), list, err,
    h('div', { class: 'acc-actions start' },
      h('button', { type: 'button', onclick: () => confirm(t('account.devices.confirmOthers'), t('account.devices.confirmOthersBody'), t('account.devices.others'),
        async () => { await ctx.pass.revokeOthers(); confirmBox.replaceChildren(); await load() }) }, t('account.devices.others')),
      h('button', { type: 'button', onclick: () => confirm(t('account.devices.confirmThis'), t('account.devices.confirmThisBody'), t('account.devices.this'), endHere) }, t('account.devices.this')),
      h('button', { class: 'danger-link', type: 'button', onclick: () => confirm(t('account.devices.confirmAll'), t('account.devices.confirmAllBody'), t('account.devices.all'),
        async () => { await ctx.pass.revokeOthers(); await endHere() }) }, t('account.devices.all'))),
    confirmBox)
}

function viewActivity(ctx: Ctx, body: HTMLElement) {
  const list = h('div', { class: 'acc-card' })
  const more = h('button', { type: 'button', hidden: true }, t('account.activity.more')) as HTMLButtonElement
  const status = h('p', { class: 'acc-sub', role: 'status' }, t('account.activity.loading'))
  let next: string | undefined
  let shown = 0
  const label = (e: ActivityEntry) => {
    const k = `account.activity.${e.kind}`
    const s = t(k)
    return s === k ? e.kind.replace(/_/g, ' ') : s
  }
  const load = async () => {
    more.disabled = true
    try {
      const p = await ctx.pass.activity(next)
      next = p.next
      shown += p.entries.length
      list.append(...p.entries.map((e) => h('div', { class: 'acc-row' },
        h('div', { class: 'acc-col' }, h('b', {}, label(e)), h('span', { class: 'acc-sub' }, [e.detail, e.ip].filter(Boolean).join(' · ') || ' ')),
        h('span', { class: 'acc-sub' }, ago(e.at)))))
      status.textContent = shown ? '' : t('account.activity.empty')
      list.hidden = !shown
      more.hidden = !next
    } catch (e) { status.textContent = `${t('account.activity.failed')} ${ctx.fail(e)}`; status.setAttribute('role', 'alert') }
    more.disabled = false
  }
  more.addEventListener('click', () => { void load() })
  list.hidden = true
  void load()
  body.replaceChildren(h('h1', {}, t('account.activity.title')), h('p', { class: 'acc-sub' }, t('account.activity.sub')), list, status, more)
}

function viewDelete(ctx: Ctx, body: HTMLElement) {
  const step1 = () => body.replaceChildren(
    h('h1', {}, t('account.delete.title')), h('p', { class: 'acc-sub' }, t('account.delete.sub')),
    h('ul', { class: 'acc-goes' }, ...[1, 2, 3, 4].map((n) => h('li', {}, t(`account.delete.goes${n}`)))),
    h('div', { class: 'acc-actions start' }, h('button', { class: 'danger', type: 'button', onclick: step2 }, t('account.delete.continue'))))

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
