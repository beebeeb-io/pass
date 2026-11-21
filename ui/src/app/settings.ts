// Settings (PM-15, 15c, 15e, 15f): a view with its own sidebar. General, Auto-lock, Autofill (extension) and Data live here;
// Account, Security and Devices open the account panel. Every key step is a PassApi call; this file only draws.
import { t } from '../i18n.ts'
import type { Autofill, Settings } from '../pass.ts'
import { setClipSecsGetter } from './clipboard.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon, iconBtn, toast } from './dom.ts'
import { IMMEDIATE_LOCK_MIN } from '../pass/types.ts'
import { canInstall, openStore } from './onboard.ts'
import { field, menu, toggleSwitch } from './ui.ts'

const AF_ROWS: [Exclude<keyof Autofill, 'never'>, string, string][] = [['enabled', 'login', 'logins'], ['offerSave', 'import', 'savePrompt']] // [field, icon, i18n suffix]

type Tab = 'general' | 'autolock' | 'autofill' | 'data' | 'desktop'
const AUTOLOCK = [IMMEDIATE_LOCK_MIN, 1, 5, 15, 30, 60, 240, 0]
const CLIPS = [15, 30, 90, 0]

const lockLabel = (m: number): string =>
  m === 0 ? t('settings.autolock.never') : m === IMMEDIATE_LOCK_MIN ? t('settings.autolock.now') : m === 1 ? t('settings.autolock.one') : m < 60 ? t('settings.autolock.min', { n: m })
    : m === 60 ? t('settings.autolock.hour') : t('settings.autolock.hours', { n: m / 60 })
const clipLabel = (s: number): string => (s === 0 ? t('settings.clip.never') : t('settings.clip.secs', { n: s }))

export const THEME_MIRROR = 'bb-pass-theme'
/** Applies the theme to the page now (web main.ts applies it at start). */
export function applyTheme(theme: Settings['theme']): void {
  if (theme === 'light' || theme === 'dark') document.documentElement.dataset.theme = theme
  else delete document.documentElement.dataset.theme
  // synchronous mirror: a reload right after the click can beat the async KV write; the host start-up reads this first
  try { localStorage.setItem(THEME_MIRROR, theme) } catch { /* no storage here (private mode, service worker) */ }
}

/** A value + chevron row control: opens a menu with the options (replaces a native select). */
function valueBtn(label: string, opts: [string, string][], cur: string, on: (v: string) => void): HTMLButtonElement {
  const shown = () => opts.find(([v]) => v === cur)?.[1] ?? cur
  const val = h('span', { class: 'v' }, shown())
  const btn = h('button', { type: 'button', class: 'set-val', 'aria-label': label, 'aria-haspopup': 'menu' }, val, icon('chevron-right', 14)) as HTMLButtonElement
  btn.addEventListener('click', () => {
    menu(btn, [opts.map(([v, l]) => ({ label: l, icon: v === cur ? 'check' : undefined, run: () => { cur = v; val.textContent = shown(); on(v) } }))], label)
  })
  return btn
}
const row = (ic: string, title: string, sub: string | undefined, ctl: Node | undefined) =>
  h('div', { class: 'set-row' }, icon(ic, 18), h('div', { class: 'txt' }, h('span', { class: 't' }, title), ...(sub ? [h('span', { class: 's' }, sub)] : [])),
    ...(ctl ? [h('div', { class: 'ctl' }, ctl)] : []))
const group = (label: string | undefined, ...rows: Node[]) =>
  [...(label ? [h('div', { class: 't-label gl' }, label)] : []), h('div', { class: 'group' }, ...rows)]

type RailTab = Tab | 'account' | 'security' | 'devices'
/** The settings rail (PM-15): back link, the Settings group, the Pass group. account.ts renders it next to its own content. */
export function settingsRail(ctx: Ctx, active: string, onTab?: (k: Tab) => void): HTMLElement {
  const hasDesktop = !!(ctx.pass.desktopStatus && ctx.pass.desktopPairStart)
  const link = (k: RailTab, ic: string, go: () => void, chev = false) =>
    h('button', { type: 'button', class: 'set-link', 'aria-current': active === k ? 'page' : undefined, onclick: go },
      icon(ic, 16), h('span', { class: 'l' }, t(`settings.nav.${k}`)), ...(chev ? [icon('chevron-right', 14)] : []))
  const tabGo = (k: Tab) => () => (onTab ? onTab(k) : ctx.go({ k: 'settings', tab: k as 'general' }))
  const acct = (k: 'account' | 'security' | 'devices') => () => ctx.go({ k: 'account', tab: k })
  const nav = h('nav', { class: 'set-nav', 'aria-label': t('settings.nav.label') },
    h('button', { type: 'button', class: 'link back', onclick: () => ctx.go({ k: 'item' }) }, icon('back', 14), t('settings.back')),
    h('div', { class: 'sec' }, t('settings.sec.settings')),
    link('general', 'gear', tabGo('general')),
    link('account', 'user', acct('account')),
    link('security', 'shield', acct('security')),
    link('devices', 'smartphone', acct('devices')),
    h('div', { class: 'sec' }, t('settings.sec.pass')),
    link('autolock', 'clock', tabGo('autolock'), true),
    link('autofill', 'login', tabGo('autofill'), true),
    link('data', 'import', tabGo('data'), true),
    ...(hasDesktop ? [link('desktop', 'lock', tabGo('desktop'), true)] : []),
    h('div', { class: 'foot' }, t('settings.rail.foot')))
  const onKey = (ev: KeyboardEvent) => {
    if (!nav.isConnected) { document.removeEventListener('keydown', onKey); return }
    if (ev.key !== 'Escape' || ev.defaultPrevented || document.querySelector('.menu, .dlg-scrim')) return
    ev.preventDefault(); ctx.go({ k: 'item' })
  }
  document.addEventListener('keydown', onKey)
  return nav
}

export function settingsPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const { pass } = ctx
  const wrap = h('div', { class: 'panel set', 'data-view': panel?.k === 'settings' && panel.tab ? 'section' : 'list' })
  const main = h('div', { class: 'set-main' })
  let tab: Tab = panel?.k === 'settings' && panel.tab ? panel.tab : 'general'
  let pinForm: 'none' | 'edit' = 'none'
  let focusAfter: (() => void) | undefined

  const saved = (p: Promise<unknown>) => p.then(() => toast(t('settings.saved')), (e) => toast(ctx.fail(e) || t('settings.failed')))
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => saved(pass.setSetting(k, v))

  async function general(): Promise<Node[]> {
    const [theme, clip] = await Promise.all([pass.getSetting('theme'), pass.getSetting('clipSecs')])
    const cur = { clip }
    setClipSecsGetter(() => cur.clip)
    const offer = ctx.opts.host === 'web' ? await canInstall(ctx.opts) : undefined
    const ext = offer ? group(undefined, row('login', t('settings.ext'), t('settings.ext.sub'),
      h('button', { type: 'button', 'data-testid': 'settings-ext-install', onclick: () => openStore(offer.url) }, t('settings.ext.install')))) : []
    return [h('h1', {}, t('settings.general.title')), ...ext, ...group(undefined,
      row('gear', t('settings.theme'), undefined, valueBtn(t('settings.theme'), [['system', t('settings.theme.system')], ['light', t('settings.theme.light')], ['dark', t('settings.theme.dark')]], theme,
        (v) => { const th = v as Settings['theme']; applyTheme(th); void set('theme', th) })),
      row('login', t('settings.lang'), undefined, valueBtn(t('settings.lang'), [['en', t('settings.lang.en')]], 'en', (v) => void set('lang', v))),
      row('copy', t('settings.clip'), t('settings.clip.sub'), valueBtn(t('settings.clip'), CLIPS.map((s): [string, string] => [String(s), clipLabel(s)]), String(clip),
        (v) => { cur.clip = Number(v); void set('clipSecs', Number(v)) })))]
  }

  function pinBox(): HTMLElement {
    const mk = (label: string) => h('input', { type: 'password', class: 'mono', inputmode: 'numeric', maxlength: '6', autocomplete: 'new-password', 'aria-label': label }) as HTMLInputElement
    const a = mk(t('settings.pin.new')), b = mk(t('settings.pin.again'))
    const fa = field({ label: t('settings.pin.new'), input: a }), fb = field({ label: t('settings.pin.again'), input: b })
    const cancel = h('button', { type: 'button', onclick: () => { pinForm = 'none'; void draw() } }, t('settings.pin.cancel'))
    const save = h('button', { class: 'primary', type: 'submit' }, t('settings.pin.save')) as HTMLButtonElement
    const form = h('form', { class: 'set-pin' }, fa.el, fb.el, h('div', { class: 'acts' }, cancel, save))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      if (save.disabled) return
      if (a.value !== b.value) return fb.setError(t('settings.pin.mismatch'))
      save.disabled = true; cancel.setAttribute('disabled', ''); save.setAttribute('aria-busy', 'true')
      try { await pass.setPin(a.value) } catch (e) {
        save.disabled = false; cancel.removeAttribute('disabled'); save.removeAttribute('aria-busy')
        return fb.setError(/pin_invalid/.test(e instanceof Error ? e.message : String(e)) ? t('settings.pin.invalid') : ctx.fail(e))
      }
      pinForm = 'none'; toast(t('settings.pin.done')); void draw()
    })
    focusAfter = () => a.focus()
    return form
  }

  async function autolock(): Promise<Node[]> {
    const [min, ask, info] = await Promise.all([pass.autoLockMinutes(), pass.getSetting('askReveal'), pass.lockInfo()])
    const pinCtl = h('div', { class: 'ctl' },
      h('button', { type: 'button', onclick: () => { pinForm = 'edit'; void draw() } }, info.pin ? t('settings.pin.change') : t('settings.pin.set')),
      ...(info.pin ? [h('button', { type: 'button', onclick: () => void pass.removePin().then(() => { toast(t('settings.pin.removed')); void draw() }, (e) => toast(ctx.fail(e))) }, t('settings.pin.remove'))] : []))
    const pk: HTMLInputElement = toggleSwitch({ label: t('settings.passkey'), checked: info.passkey, onChange: (on) => {
      pk.disabled = true
      const p = on ? pass.enrollPasskey() : pass.removePasskey()
      p.then(() => toast(t('settings.saved')), (e) => {
        pk.checked = !on
        if (e instanceof Error && e.name === 'NotAllowedError') return // cancelled: nothing changed
        toast(/passkey_no_prf|NotSupported/.test(e instanceof Error ? e.name + e.message : String(e)) ? t('settings.passkey.noprf') : ctx.fail(e))
      }).finally(() => { pk.disabled = false })
    } })
    const lockRow = h('button', { type: 'button', 'aria-label': t('settings.lockNow'), class: 'set-row set-btn', onclick: () => void pass.lock().then(() => ctx.render()) },
      icon('lock', 18), h('div', { class: 'txt' }, h('span', { class: 't' }, t('settings.lockNow'))), h('div', { class: 'ctl' }, h('kbd', { class: 'kbd' }, 'Ctrl Shift L')))
    return [h('h1', {}, t('settings.autolock.title')), ...group(t('settings.autolock.group'),
      row('clock', t('settings.autolock.after'), undefined, valueBtn(t('settings.autolock.after'), AUTOLOCK.map((m): [string, string] => [String(m), lockLabel(m)]), String(min),
        (v) => void saved(pass.setAutoLockMinutes(Number(v))))),
      row('key', t('settings.pin'), info.pin ? t('settings.pin.on') : t('settings.pin.off'), pinCtl),
      ...(pinForm === 'edit' ? [pinBox()] : []),
      ...(info.passkeyAvailable && typeof PublicKeyCredential !== 'undefined' ? [row('identity', t('settings.passkey'), t('settings.passkey.sub'), pk)] : []),
      row('eye', t('settings.ask'), t('settings.ask.sub'), toggleSwitch({ label: t('settings.ask'), checked: ask, onChange: (on) => void set('askReveal', on) })),
      lockRow),
    h('p', { class: 'note' }, t('settings.autolock.note'))]
  }

  async function autofill(): Promise<Node[]> {
    const [never, cur] = await Promise.all([pass.neverOfferList(), pass.getSetting('autofill')])
    const switches = AF_ROWS.map(([k, ic, i]) => row(ic, t(`settings.autofill.${i}`), undefined,
      toggleSwitch({ label: t(`settings.autofill.${i}`), checked: cur[k], onChange: (on) => { cur[k] = on; void saved(pass.setSetting('autofill', { ...cur })) } })))
    const add = h('input', { type: 'text', placeholder: 'example.com', 'aria-label': t('settings.never.site'), autocomplete: 'off' }) as HTMLInputElement
    const addF = field({ icon: 'globe', input: add })
    const addForm = h('form', { class: 'set-add' }, addF.el, h('button', { type: 'submit' }, t('settings.never.add')))
    addForm.addEventListener('submit', async (ev) => { ev.preventDefault(); if (add.value.trim()) { await pass.setNeverOffer(add.value, true); void draw() } })
    const sites = never.length
      ? never.map((s) => row('globe', s, t('settings.never.rowsub'), h('button', { class: 'sm pill', type: 'button', 'aria-label': t('settings.never.again', { site: s }),
        onclick: async () => { await pass.setNeverOffer(s, false); void draw() } }, t('settings.never.remove'))))
      : [h('div', { class: 'set-row set-none' }, h('span', { class: 't' }, t('settings.never.none')))]
    return [h('h1', {}, t('settings.autofill.title')), ...group(t('settings.autofill.group'), ...switches),
      ...group(t('settings.never.title'), ...sites, addForm)]
  }

  async function data(): Promise<Node[]> {
    const link = (ic: string, k: string, p: Panel, val?: string) => h('button', { class: 'set-row set-btn', type: 'button', onclick: () => ctx.go(p) },
      icon(ic, 18), h('span', { class: 'txt' }, h('span', { class: 't' }, t(`settings.data.${k}`)), h('span', { class: 's' }, t(`settings.data.${k}.sub`))),
      h('span', { class: 'ctl set-val' }, ...(val ? [h('span', { class: 'v' }, val)] : []), icon('chevron-right', 14)))
    let weak: string | undefined, travel: string | undefined
    try { weak = t('settings.data.health.weak', { n: (await pass.healthReport(ctx.vaults.map((v) => v.id))).weak.length }) } catch { /* no count */ }
    try { if (pass.travelState) travel = t((await pass.travelState()) ? 'settings.data.on' : 'settings.data.off') } catch { /* no state */ }
    return [h('h1', {}, t('settings.data.title')),
      ...group(t('settings.data.group'), link('import', 'import', { k: 'import' }), link('import', 'export', { k: 'export' })),
      ...group(t('settings.data.tools'), link('sh-heart', 'health', { k: 'health' }, weak), link('sh-plane', 'travel', { k: 'travel' }, travel))]
  }

  /** Pairing with Beebeeb Pass desktop (extension only: the ops are missing on the web, so the tab never shows). */
  let pairing: { code: string } | { msg: string } | undefined
  async function desktop(): Promise<Node[]> {
    let st: Awaited<ReturnType<NonNullable<typeof pass.desktopStatus>>>
    try { st = await pass.desktopStatus!() } catch (e) {
      return [h('h1', {}, t('settings.desktop.title')), h('div', { class: 'error', role: 'alert' }, ctx.fail(e) || t('settings.desktop.failed'))]
    }
    const fail = (e: unknown) => { pairing = { msg: ctx.fail(e) || t('settings.desktop.failed') }; void draw() }
    const body = (): Node[] => {
      if (pairing && 'code' in pairing) {
        const go = h('button', { class: 'primary', type: 'button' }, t('settings.desktop.confirm'))
        const cancel = h('button', { type: 'button', onclick: () => { pairing = undefined; void pass.desktopPairCancel?.().catch(() => {}); void draw() } }, t('settings.desktop.cancel'))
        go.addEventListener('click', () => {
          go.setAttribute('disabled', ''); go.textContent = t('settings.desktop.waiting')
          pass.desktopPairConfirm!().then((r) => { pairing = r === 'paired' ? undefined : { msg: t('settings.desktop.refused') }; if (r === 'paired') toast(t('settings.desktop.done')); void draw() }, fail)
        })
        return [h('div', { class: 'set-pin' }, h('span', { class: 's' }, t('settings.desktop.codeLabel')),
          h('div', { class: 'auth-code dk-code', role: 'status', 'aria-label': t('settings.desktop.codeLabel') }, pairing.code),
          h('p', { class: 'sub' }, t('settings.desktop.codeHint')), h('div', { class: 'ctl' }, go, cancel))]
      }
      const err = pairing ? [h('div', { class: 'error', role: 'alert' }, pairing.msg)] : []
      let sub: string, ctl: Node | undefined
      if (!st.host) sub = t('settings.desktop.none')
      else if (st.paired) {
        sub = t('settings.desktop.paired', { browser: st.browser ? ` (${st.browser})` : '' })
        ctl = h('button', { type: 'button', onclick: () => void pass.desktopUnpair!().then(() => { toast(t('settings.desktop.removed')); void draw() }, fail) }, t('settings.desktop.remove'))
      } else if (st.app === 'closed') sub = t('settings.desktop.closed')
      else if (st.app === 'signed_out') sub = t('settings.desktop.signedOut')
      else {
        sub = t('settings.desktop.ready')
        ctl = h('button', { class: 'primary', type: 'button', onclick: () => {
          pairing = undefined
          pass.desktopPairStart!().then((r) => { pairing = { code: r.code }; void draw() }, fail)
        } }, t('settings.desktop.pair'))
      }
      return [...group(t('settings.desktop.group'), row('lock', t('settings.desktop.row'), sub, ctl)), ...err]
    }
    return [h('h1', {}, t('settings.desktop.title')), ...body(), h('p', { class: 'note' }, t('settings.desktop.note'))]
  }

  const BODY: Record<Tab, () => Promise<Node[]> | Node[]> = { general, autolock, autofill, data, desktop }
  let seq = 0
  const mback = h('button', { type: 'button', class: 'link set-mback', onclick: () => { wrap.dataset.view = 'list' } }, icon('back', 14), t('settings.sec.settings'))
  async function draw() {
    const mine = ++seq
    let body: Node[]
    try { body = await BODY[tab]() } catch (e) { body = [h('div', { class: 'error', role: 'alert' }, ctx.fail(e))] }
    if (mine !== seq) return
    main.replaceChildren(mback, ...body)
    wrap.replaceChildren(settingsRail(ctx, tab, (k) => { tab = k; pinForm = 'none'; wrap.dataset.view = 'section'; void draw() }), main)
    const f = focusAfter; focusAfter = undefined
    if (f) setTimeout(f, 0)
  }
  wrap.replaceChildren(settingsRail(ctx, tab, (k) => { tab = k; pinForm = 'none'; wrap.dataset.view = 'section'; void draw() }), main)
  void draw()
  return wrap
}
