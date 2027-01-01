// Settings (PM-15, 15c, 15e, 15f): a view with its own sidebar. General, Auto-lock, Autofill (extension) and Data live here;
// Account, Sign-in and security and Devices open the account panel. Every key step is a PassApi call; this file only draws.
import { t } from '../i18n.ts'
import { BROWSER_CLOSE_MIN, DEFAULT_AUTOLOCK_MIN, STAY_UNLOCKED_CHOICES } from '../pass/types.ts'
import type { Autofill, Settings } from '../pass.ts'
import { setSiteIconsEnabled } from './icons.ts'
import { logoMark } from '../logo.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon, toast } from './dom.ts'
import { callout, confirmDialog, dialog, field, menu, pill, segmented, toggleSwitch } from './ui.ts'
import { askSignOut, signingOut } from './signout.ts'
import { openKeyEntry } from './key-entry.ts'
import { writable } from './plan.ts'
import { canInstall, openStore } from './onboard.ts'
import { appsRows } from './apps-card.ts'

type Tab = 'general' | 'autolock' | 'autofill' | 'appearance' | 'data' | 'desktop' | 'about'

export const THEME_MIRROR = 'bb-pass-theme'
/** Applies the theme to the page now (web main.ts applies it at start). */
export function applyTheme(theme: Settings['theme']): void {
  if (theme === 'light' || theme === 'dark') document.documentElement.dataset.theme = theme
  else delete document.documentElement.dataset.theme
  // synchronous mirror: a reload right after the click can beat the async KV write; the host start-up reads this first
  try { localStorage.setItem(THEME_MIRROR, theme) } catch { /* no storage here (private mode, service worker) */ }
}

/** Top of Settings: approve a new device (opens the camera where there is one, else a field for the pairing code or link). */
const newDeviceBtn = (ctx: Ctx) => h('button', { class: 'sm signin-new', type: 'button', onclick: () => ctx.go({ k: 'approve' }) }, icon('smartphone', 15), ' ', t('link.newDevice'))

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
  h('div', { class: 'set-row' }, ...(ic ? [icon(ic, 18)] : []), h('div', { class: 'txt' }, h('span', { class: 't' }, title), ...(sub ? [h('span', { class: 's' }, sub)] : [])),
    ...(ctl ? [h('div', { class: 'ctl' }, ctl)] : []))
const group = (label: string | undefined, ...rows: Node[]) =>
  [...(label ? [h('div', { class: 't-label gl' }, label)] : []), h('div', { class: 'group' }, ...rows)]

type RailTab = Tab | 'account' | 'security' | 'devices'
const RAIL: [Tab | 'account', string][] = [['account', 'user'], ['autolock', 'fingerprint'], ['autofill', 'bolt'], ['appearance', 'sparkle'], ['desktop', 'laptop'], ['data', 'download'], ['about', 'info']]
const EXTENSION_ONLY: string[] = ['autofill', 'desktop']
/** Filling pages and the desktop app only work in the extension: the web vault has no such panes. */
export const railTabs = (extension: boolean): [Tab | 'account', string][] => RAIL.filter(([k]) => extension || !EXTENSION_ONLY.includes(k))
/** The pane a link opens: "General" of older links, no pane, and one that only the extension has, are Auto-lock. */
export const paneOf = (want: string | undefined, extension: boolean): Tab =>
  !want || want === 'general' || (!extension && EXTENSION_ONLY.includes(want)) ? 'autolock' : (want as Tab)
/** The settings rail (frames 37 to 59): the back button with "Settings", then the panes. account.ts renders it next to its own content. */
export function settingsRail(ctx: Ctx, active: string, onTab?: (k: Tab) => void): HTMLElement {
  const cur: RailTab = active === 'security' || active === 'devices' || active === 'activity' || active === 'delete' ? 'account' : (active as RailTab)
  const link = (k: Tab | 'account', ic: string) =>
    h('button', { type: 'button', class: 'set-link', 'aria-current': cur === k ? 'page' : undefined,
      onclick: () => (k === 'account' ? ctx.go({ k: 'account', tab: 'account' }) : onTab ? onTab(k) : ctx.go({ k: 'settings', tab: k as 'general' })) },
      icon(ic, 16), h('span', { class: 'l' }, t(`set2.nav.${k}`)))
  const nav = h('nav', { class: 'set-nav', 'aria-label': t('settings.nav.label') },
    h('div', { class: 'set-top' },
      h('button', { type: 'button', class: 'set-back', 'aria-label': t('settings.back'), onclick: () => ctx.go({ k: 'item' }) }, icon('back', 14)),
      h('span', { class: 'set-ttl' }, t('settings.sec.settings'))),
    ...railTabs(ctx.opts.host === 'extension').map(([k, ic]) => link(k, ic)))
  const onKey = (ev: KeyboardEvent) => {
    if (!nav.isConnected) { document.removeEventListener('keydown', onKey); return }
    if (ev.key !== 'Escape' || ev.defaultPrevented || document.querySelector('.menu, .dlg-scrim')) return
    ev.preventDefault(); ctx.go({ k: 'item' })
  }
  document.addEventListener('keydown', onKey)
  return nav
}

const DENSITY_KEY = 'bb-pass-density'
const isMac = (): boolean => /Mac/i.test(typeof navigator === 'undefined' ? '' : navigator.platform || navigator.userAgent)
const isWindows = (): boolean => /Win/i.test(typeof navigator === 'undefined' ? '' : navigator.platform || navigator.userAgent)
const browserName = (): string => { const u = typeof navigator === 'undefined' ? '' : navigator.userAgent; return /Firefox/.test(u) ? 'Firefox' : /Edg\//.test(u) ? 'Edge' : /Chrome/.test(u) ? 'Chrome' : 'browser' }
const chromeApi = (): any => (globalThis as any).chrome
const STAY_KEY: Record<number, string> = { 15: 'set2.us.15', 60: 'set2.us.60', 240: 'set2.us.240', [BROWSER_CLOSE_MIN]: 'set2.us.close' }
/** The Stay-unlocked segments: the four wizard choices; the 30-day default (persisted) gets its own segment while it is the current value. */
export const stayChoices = (min: number): [number, string][] => {
  const c: [number, string][] = STAY_UNLOCKED_CHOICES.map((m) => [m, t(STAY_KEY[m])])
  if (min === DEFAULT_AUTOLOCK_MIN) c.push([DEFAULT_AUTOLOCK_MIN, '30 days'])
  return c
}

/** A card of rows; the first row of each card has no rule. */
const card = (...rows: Node[]) => h('div', { class: 'group set-card' }, ...rows)
const h2 = (text: string, sub?: string) => h('div', { class: 'set-h2' }, h('h2', {}, text), ...(sub ? [h('p', {}, sub)] : []))
const arrow = (ic: string, title: string, go: () => void, ctl?: Node) =>
  h('button', { type: 'button', class: 'set-row set-btn set-plain', onclick: go }, h('div', { class: 'txt' }, h('span', { class: 't' }, title)), h('div', { class: 'ctl' }, ctl ?? icon(ic, 14)))

export function settingsPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const { pass } = ctx
  const ext = ctx.opts.host === 'extension'
  const want = panel?.k === 'settings' ? panel.tab : undefined
  // On a phone width: the list of sections, or one section. Wider, both stand next to each other.
  const wrap = h('div', { class: 'panel set', 'data-view': want ? 'section' : 'list' })
  const main = h('div', { class: 'set-main' })
  const mback = h('button', { type: 'button', class: 'link set-mback', onclick: () => { wrap.dataset.view = 'list' } }, icon('back', 14), t('settings.sec.settings'))
  const tab = paneOf(want, ext)
  let pinForm: 'none' | 'edit' = 'none'
  let focusAfter: (() => void) | undefined

  const saved = (p: Promise<unknown>) => p.then(() => toast(t('settings.saved')), (e) => toast(ctx.fail(e) || t('settings.failed')))
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => saved(pass.setSetting(k, v))
  // A section is a page of its own, so Back goes to the list, and a redraw of the app keeps it open.
  const goTab = (k: Tab) => {
    if (pairing && 'code' in pairing) void pass.desktopPairCancel?.().catch(() => {}) // its code is gone with this page
    ctx.go({ k: 'settings', tab: k as 'general' })
  }
  const seg = <T extends string>(label: string, options: { value: T; label: string }[], value: T, onChange: (v: T) => void) => segmented({ label, options, value, onChange })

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


  async function desktopState() {
    try { return pass.desktopStatus ? await pass.desktopStatus() : undefined } catch { return undefined }
  }
  const unpair = async (): Promise<boolean> => {
    if (!await confirmDialog({ title: t('set2.desk.unpair.confirm'), body: t('set2.desk.unpair.body'), confirm: t('set2.dk.unpair'), cancel: t('settings.desktop.cancel'), danger: true })) return false
    try { await pass.desktopUnpair!(); toast(t('settings.desktop.removed')); return true } catch (e) { toast(ctx.fail(e) || t('settings.desktop.failed')); return false }
  }
  /** The "via the desktop" switch: on while paired. Switching on without a pairing takes you to the Desktop app pane; off unpairs. */
  function desktopSwitch(label: string, paired: boolean): HTMLInputElement {
    const sw: HTMLInputElement = toggleSwitch({ label, checked: paired, onChange: (on) => {
      if (on) { sw.checked = false; toast(t('set2.desk.switch.off')); goTab('desktop'); return }
      void unpair().then((ok) => { if (ok) void draw(); else sw.checked = true })
    } })
    return sw
  }

  async function autolock(): Promise<Node[]> {
    const [min, sleep, info, dk] = await Promise.all([pass.autoLockMinutes(), pass.getSetting('lockOnSleep'), pass.lockInfo(), desktopState()])
    const pinCtl = h('div', { class: 'ctl' },
      ...(info.pin ? [h('button', { type: 'button', onclick: () => void pass.removePin().then(() => { toast(t('settings.pin.removed')); void draw() }, (e) => toast(ctx.fail(e))) }, t('settings.pin.remove'))] : []),
      h('button', { type: 'button', onclick: () => { pinForm = 'edit'; void draw() } }, info.pin ? t('settings.pin.change') : t('settings.pin.set')))
    const pk: HTMLInputElement = toggleSwitch({ label: t('settings.passkey'), checked: info.passkey, onChange: (on) => {
      pk.disabled = true
      const p = on ? pass.enrollPasskey() : pass.removePasskey()
      p.then(() => toast(t('settings.saved')), (e) => {
        pk.checked = !on
        if (e instanceof Error && e.name === 'NotAllowedError') return
        toast(/passkey_no_prf|NotSupported/.test(e instanceof Error ? e.name + e.message : String(e)) ? t('settings.passkey.noprf') : ctx.fail(e))
      }).finally(() => { pk.disabled = false })
    } })
    const choices = stayChoices(min)
    const stay = seg('Stay unlocked', choices.map(([m, l]) => ({ value: String(m), label: l })), String(choices.find(([m]) => m === min)?.[0] ?? ''), (v) => void saved(pass.setAutoLockMinutes(Number(v)).then(() => ctx.stayChanged?.(Number(v)))))
    const touchLabel = t(isMac() ? 'set2.us.touch' : isWindows() ? 'set2.us.hello' : 'set2.dk.unlock')
    return [h('h1', {}, t('set2.us.title')),
      card(
        // Only the extension can ask the desktop app.
        ...(ext ? [row('fingerprint', touchLabel, t(isMac() || isWindows() ? 'set2.us.touch.sub' : 'set2.us.desk.sub'), desktopSwitch(touchLabel, !!dk?.paired))] : []),
        row('lock', t('settings.pin'), t('set2.us.pin.sub'), pinCtl),
        ...(pinForm === 'edit' ? [pinBox()] : []),
        ...(info.passkeyAvailable && typeof PublicKeyCredential !== 'undefined' ? [row('passkey', t('settings.passkey'), t('settings.passkey.sub'), pk)] : []),
        row('clock', t('set2.us.stay'), t('set2.us.stay.sub'), stay),
        // Only the extension hears from the browser that the computer sleeps.
        ...(ext ? [row('lock', t('set2.us.sleep'), undefined, toggleSwitch({ label: t('set2.us.sleep'), checked: sleep, onChange: (on) => void set('lockOnSleep', on) }))] : [])),
      card(row('key', t('set2.mk.title'), t('set2.mk.sub'), undefined))]
  }

  async function autofill(): Promise<Node[]> {
    const [never, cur] = await Promise.all([pass.neverOfferList(), pass.getSetting('autofill')])
    const sw = (k: Exclude<keyof Autofill, 'never'>, key: string, sub?: boolean) => row('', t('set2.af.' + key), sub ? t('set2.af.' + key + '.sub') : undefined,
      toggleSwitch({ label: t('set2.af.' + key), checked: cur[k], onChange: (on) => { cur[k] = on; void saved(pass.setSetting('autofill', { ...cur })) } }))
    const setNever = async (site: string, on: boolean) => { try { await pass.setNeverOffer(site, on); void draw() } catch (e) { toast(ctx.fail(e) || t('settings.failed')) } }
    const add = h('input', { type: 'text', placeholder: t('set2.af.add'), 'aria-label': t('settings.never.site'), autocomplete: 'off' }) as HTMLInputElement
    const addForm = h('form', { class: 'set-add' }, icon('plus', 16), add)
    addForm.addEventListener('submit', async (ev) => { ev.preventDefault(); if (add.value.trim()) await setNever(add.value, true) })
    const sites = never.map((x) => h('div', { class: 'set-row set-site' }, h('div', { class: 'txt' }, h('span', { class: 't' }, x)),
      h('button', { class: 'set-x', type: 'button', 'aria-label': t('set2.af.remove', { site: x }), onclick: () => void setNever(x, false) }, icon('x', 14))))
    return [h('h1', {}, t('set2.af.title')),
      card(sw('enabled', 'enabled', true), sw('fillOnClick', 'click', true), sw('suggestOtp', 'otp', true), sw('offerSave', 'save'), sw('offerUpdate', 'update')),
      h2(t('set2.af.never')), card(...sites, addForm)]
  }

  async function appearance(): Promise<Node[]> {
    const [theme, icons] = await Promise.all([pass.getSetting('theme'), pass.getSetting('siteIcons')])
    let dens = 'comfortable'
    try { dens = localStorage.getItem(DENSITY_KEY) === 'compact' ? 'compact' : 'comfortable' } catch { /* no storage */ }
    const tile = (v: Settings['theme'], label: string) => {
      const b = h('button', { type: 'button', class: 'set-theme ' + v, 'aria-pressed': String(theme === v), onclick: () => {
        wrap.querySelectorAll('.set-theme').forEach((x) => x.setAttribute('aria-pressed', String(x === b)))
        applyTheme(v); void set('theme', v)
      } }, h('span', { class: 'pv' }), h('span', { class: 'n' }, label))
      return b
    }
    const setDensity = (v: string) => {
      try { localStorage.setItem(DENSITY_KEY, v) } catch { /* no storage */ }
      document.documentElement.dataset.density = v; toast(t('settings.saved'))
    }
    return [h('h1', {}, t('set2.ap.title')),
      h('div', { class: 'set-themes' }, tile('system', t('set2.ap.system')), tile('dark', t('set2.ap.dark')), tile('light', t('set2.ap.light'))),
      card(
        row('', t('set2.ap.density'), t('set2.ap.density.sub'), seg(t('set2.ap.density'), [{ value: 'comfortable', label: t('set2.ap.comfy') }, { value: 'compact', label: t('set2.ap.compact') }], dens, setDensity)),
        row('', t('set2.ap.icons'), t('set2.ap.icons.sub'), toggleSwitch({ label: t('set2.ap.icons'), checked: icons, onChange: (on) => {
          setSiteIconsEnabled(on); void set('siteIcons', on).then(() => ctx.drawAll())
        } })),
        row('', t('set2.ap.lang'), undefined, valueBtn(t('set2.ap.lang'), [['en', t('settings.lang.en')]], 'en', (v) => void set('lang', v))))]
  }

  /** Pairing with Beebeeb Pass desktop (extension only: the ops are missing on the web, the pane then shows the unpaired card). */
  let pairing: { code: string } | { msg: string } | undefined
  async function desktop(): Promise<Node[]> {
    const st = await desktopState()
    const fail = (e: unknown) => { pairing = { msg: ctx.fail(e) || t('settings.desktop.failed') }; void draw() }
    const tileIc = h('span', { class: 'set-tile' }, icon('laptop', 20))
    const head = (title: string, sub: string, ok: boolean) => h('div', { class: 'set-row set-dk' }, tileIc, h('div', { class: 'txt' }, h('span', { class: 't' }, title), h('span', { class: 's' }, sub)),
      h('div', { class: 'ctl' }, pill(ok ? t('set2.dk.connected') : t('set2.dk.not'), ok ? 'ok' : 'neutral')))
    const getBtn = h('a', { class: 'btn set-get', href: 'https://beebeeb.io/download', target: '_blank', rel: 'noopener noreferrer' }, icon('download', 16), t('set2.dk.get'))
    if (pairing && 'code' in pairing) {
      const go = h('button', { class: 'primary', type: 'button' }, t('settings.desktop.confirm'))
      const cancel = h('button', { type: 'button', onclick: () => { pairing = undefined; void pass.desktopPairCancel?.().catch(() => {}); void draw() } }, t('settings.desktop.cancel'))
      go.addEventListener('click', () => {
        go.setAttribute('disabled', ''); go.textContent = t('settings.desktop.waiting')
        pass.desktopPairConfirm!().then((r) => { pairing = r === 'paired' ? undefined : { msg: t('settings.desktop.refused') }; if (r === 'paired') toast(t('settings.desktop.done')); void draw() }, fail)
      })
      return [h('h1', {}, t('set2.dk.title')), card(h('div', { class: 'set-pin' }, h('span', { class: 's' }, t('settings.desktop.codeLabel')),
        h('div', { class: 'auth-code dk-code', role: 'status', 'aria-label': t('settings.desktop.codeLabel') }, pairing.code),
        h('p', { class: 'sub' }, t('settings.desktop.codeHint')), h('div', { class: 'acts' }, cancel, go)))]
    }
    const err = pairing ? [h('div', { class: 'error', role: 'alert' }, pairing.msg)] : []
    if (st?.paired) {
      return [h('h1', {}, t('set2.dk.title')),
        card(head(t('set2.dk.name'), t('set2.dk.paired', { browser: st.browser ? ' (' + st.browser + ')' : '' }), true),
          row('fingerprint', t('set2.dk.unlock'), t('set2.dk.unlock.sub'), desktopSwitch(t('set2.dk.unlock'), true))),
        ...err, h('div', { class: 'set-acts' }, h('button', { type: 'button', onclick: () => void unpair().then((ok) => { if (ok) void draw() }) }, t('set2.dk.unpair')))]
    }
    const sub = !st ? t('set2.dk.unpaired.sub') : !st.host ? t('settings.desktop.none') : st.app === 'closed' ? t('settings.desktop.closed') : st.app === 'signed_out' ? t('settings.desktop.signedOut') : t('set2.dk.unpaired.sub')
    const canPair = !!(st?.host && st.app !== 'closed' && st.app !== 'signed_out' && pass.desktopPairStart)
    const pair = h('button', { class: 'primary', type: 'button', disabled: canPair ? undefined : '', onclick: () => {
      pairing = undefined
      pass.desktopPairStart!().then((r) => { pairing = { code: r.code }; void draw() }, fail)
    } }, t('set2.dk.pair'))
    return [h('h1', {}, t('set2.dk.title')), card(head(t('set2.dk.notpaired'), sub, false)),
      card(row('fingerprint', t('set2.dk.f1'), t('set2.dk.f1.sub'), undefined), row('', t('set2.dk.f2'), t('set2.dk.f2.sub'), undefined), row('', t('set2.dk.f3'), t('set2.dk.f3.sub'), undefined)),
      ...err, h('div', { class: 'set-acts' }, pair, getBtn)]
  }

  const SOURCES: [string, string][] = [['1Password', 'lock'], ['Bitwarden', 'lock'], ['LastPass', 'lock'], ['Chrome', 'globe'], ['Firefox', 'globe'], ['Proton Pass', 'lock'], ['Dashlane', 'lock'], ['KeePass', 'key'], ['CSV', 'file']]
  function data(): Node[] {
    const toImport = () => ctx.go({ k: 'import' })
    const drop = h('button', { type: 'button', class: 'set-drop', onclick: toImport }, icon('upload', 16), t('set2.ie.drop'))
    drop.addEventListener('dragover', (ev) => ev.preventDefault())
    drop.addEventListener('drop', (ev) => { ev.preventDefault(); toImport() })
    const may = writable(ctx)
    return [h('h1', {}, t('set2.ie.title')),
      ...(may ? [h('div', { class: 'set-src' }, ...SOURCES.map(([n, ic]) => h('button', { type: 'button', class: 'set-srcb', onclick: toImport }, icon(ic, 16), h('span', {}, n)))),
        drop] : []), h2(t('set2.ie.export')),
      card(row('lock', t('set2.ie.enc'), t('set2.ie.enc.sub'), h('button', { type: 'button', onclick: () => ctx.go({ k: 'export' }) }, t('set2.ie.enc.btn'))),
        row('file', t('set2.ie.csv'), t('set2.ie.csv.sub'), h('button', { type: 'button', onclick: () => ctx.go({ k: 'export', format: 'csv' }) }, t('set2.ie.csv.btn')))),
      callout({ tone: 'warn', icon: 'info', body: t('set2.ie.warn' ) })]
  }

  async function about(): Promise<Node[]> {
    const [email, dk, offer] = await Promise.all([pass.email().catch(() => ''), desktopState(), ext ? Promise.resolve(undefined) : canInstall(ctx.opts)])
    const cr = chromeApi()
    const version: string = (ext && cr?.runtime?.getManifest?.().version) || 'web'
    const update = () => {
      if (!cr?.runtime?.requestUpdateCheck) return toast(t('set2.ab.upd.store'))
      Promise.resolve(cr.runtime.requestUpdateCheck()).then((r: any) => {
        const status = Array.isArray(r) ? r[0] : r?.status
        toast(status === 'update_available' ? t('set2.ab.upd.new') : status === 'throttled' ? t('set2.ab.upd.wait') : t('set2.ab.upd.ok'))
      }, () => toast(t('set2.ab.upd.store')))
    }
    const setup = () => { location.hash = '#welcome-again'; location.reload() }
    const licences = () => {
      const d = dialog({ title: t('set2.ab.licences'), body: [h('p', {}, t('set2.ab.lic.body')), h('a', { href: 'https://beebeeb.io/licenses', target: '_blank', rel: 'noopener noreferrer' }, t('set2.ab.lic.link'))],
        actions: [h('button', { type: 'button', class: 'primary', onclick: () => d.close() }, t('set2.ab.close')) as HTMLButtonElement] })
    }
    const signOut = h('button', { type: 'button', class: 'set-signout', onclick: async () => { if (!(await askSignOut(pass, (vaultId, itemId) => openKeyEntry(ctx, itemId, vaultId), ctx.opts.typingElsewhere?.()))) return; try { await signingOut(() => pass.signOut()) } catch { /* wiped locally either way */ } await ctx.render() } }, icon('x', 14), t('set2.ab.signout'))
    return [h('div', { class: 'set-about' }, h('span', { class: 'set-logo' }, logoMark(56)),
        h('div', {}, h('h1', {}, t('set2.ab.name')), h('div', { class: 'ver' }, t('set2.ab.version', { v: version, browser: browserName() })))),
      card(h('div', { class: 'set-row' }, h('div', { class: 'txt' }, h('span', { class: 't' }, t('set2.ab.account'))), h('div', { class: 'ctl set-mail' }, email)),
        ...(ext ? [h('div', { class: 'set-row' }, icon('laptop', 18), h('div', { class: 'txt' }, h('span', { class: 't' }, t('set2.ab.desktop')), h('span', { class: 's' }, dk?.paired ? t('set2.dk.connected') : t('set2.dk.notpaired'))),
          h('div', { class: 'ctl' }, pill(dk?.paired ? t('set2.dk.connected') : t('set2.dk.not'), dk?.paired ? 'ok' : 'neutral')))] : []),
        arrow('chevron-right', t('set2.ab.updates'), update)),
      ...(offer ? [card(h('div', { class: 'set-row' }, icon('globe', 18), h('div', { class: 'txt' }, h('span', { class: 't' }, t('settings.ext')), h('span', { class: 's' }, t('settings.ext.sub'))),
        h('div', { class: 'ctl' }, h('button', { type: 'button', onclick: () => openStore(offer.url) }, t('onboard.install', { browser: t(`onboard.browser.${offer.browser}`) })))))] : []),
      card(...(ext ? [arrow('chevron-right', t('set2.ab.setup'), setup)] : []),
        h('a', { class: 'set-row set-btn set-plain', href: 'https://beebeeb.io/privacy', target: '_blank', rel: 'noopener noreferrer' }, h('div', { class: 'txt' }, h('span', { class: 't' }, t('set2.ab.privacy'))), h('div', { class: 'ctl' }, icon('link-out', 14))),
        arrow('chevron-right', t('set2.ab.licences'), licences)),
      h2(t('apps.title')),
      card(...appsRows()),
      signOut]
  }

  const BODY: Record<Tab, () => Promise<Node[]> | Node[]> = { general: autolock, autolock, autofill, appearance, data, desktop, about }
  let seq = 0
  async function draw() {
    const mine = ++seq
    let body: Node[]
    try { body = await BODY[tab]() } catch (e) { body = [h('div', { class: 'error', role: 'alert' }, ctx.fail(e))] }
    if (mine !== seq) return
    main.replaceChildren(mback, newDeviceBtn(ctx), ...body)
    wrap.replaceChildren(settingsRail(ctx, tab, goTab), main)
    const f = focusAfter; focusAfter = undefined
    if (f) setTimeout(f, 0)
  }
  wrap.replaceChildren(settingsRail(ctx, tab, goTab), main)
  void draw()
  return wrap
}
