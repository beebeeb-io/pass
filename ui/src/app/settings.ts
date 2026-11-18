// Settings (PM-15, 15c, 15e, 15f): a view with its own sidebar. General, Auto-lock, Autofill (extension) and Data live here;
// Account, Security and Devices open the account panel. Every key step is a PassApi call; this file only draws.
import { t } from '../i18n.ts'
import type { PassApi, Settings } from '../pass.ts'
import { setClipSecsGetter } from './clipboard.ts'
import type { Ctx, Panel } from './ctx.ts'
import { h, icon, iconBtn, toast } from './dom.ts'

/** Autofill switches, KV key `autofill`. Identical to extension/src/detect.ts (Autofill, AUTOFILL_DEFAULT, normAutofill). */
export interface Autofill { logins: boolean; cards: boolean; identities: boolean; totp: boolean; savePrompt: boolean }
export const AUTOFILL_DEFAULT: Autofill = { logins: true, cards: true, identities: true, totp: true, savePrompt: true }
export function normAutofill(raw: unknown): Autofill {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const o = { ...AUTOFILL_DEFAULT }
  for (const k of Object.keys(o) as (keyof Autofill)[]) if (typeof r[k] === 'boolean') o[k] = r[k] as boolean
  return o
}
const AF_ROWS: [keyof Autofill, string][] = [['logins', 'login'], ['cards', 'card'], ['identities', 'identity'], ['totp', 'clock'], ['savePrompt', 'import']]
// PassApi.getSetting/setSetting are typed for the fixed Settings keys; the `autofill` key needs the pass/ layer to accept it (see report).
type AfKey = Parameters<PassApi['getSetting']>[0]
const AF = 'autofill' as AfKey

type Tab = 'general' | 'autolock' | 'autofill' | 'data'
const AUTOLOCK = [1, 5, 15, 30, 60, 240, 0]
const CLIPS = [15, 30, 90, 0]

const lockLabel = (m: number): string =>
  m === 0 ? t('settings.autolock.never') : m === 1 ? t('settings.autolock.one') : m < 60 ? t('settings.autolock.min', { n: m })
    : m === 60 ? t('settings.autolock.hour') : t('settings.autolock.hours', { n: m / 60 })
const clipLabel = (s: number): string => (s === 0 ? t('settings.clip.never') : t('settings.clip.secs', { n: s }))

/** Applies the theme to the page now (web main.ts applies it at start). */
export function applyTheme(theme: Settings['theme']): void {
  if (theme === 'light' || theme === 'dark') document.documentElement.dataset.theme = theme
  else delete document.documentElement.dataset.theme
}

function select(label: string, opts: [string, string][], cur: string, on: (v: string) => void): HTMLSelectElement {
  const sel = h('select', { 'aria-label': label }, ...opts.map(([v, l]) => h('option', { value: v, selected: v === cur }, l))) as HTMLSelectElement
  sel.addEventListener('change', () => on(sel.value))
  return sel
}
function toggle(label: string, on: boolean, change: (v: boolean) => void): HTMLInputElement {
  const box = h('input', { class: 'sw', type: 'checkbox', role: 'switch', 'aria-label': label, checked: on }) as HTMLInputElement
  box.addEventListener('change', () => change(box.checked))
  return box
}
const row = (ic: string, title: string, sub: string | undefined, ctl: Node | undefined) =>
  h('div', { class: 'set-row' }, icon(ic, 18), h('div', { class: 'txt' }, h('span', { class: 't' }, title), ...(sub ? [h('span', { class: 's' }, sub)] : [])),
    ...(ctl ? [h('div', { class: 'ctl' }, ctl)] : []))
const group = (label: string | undefined, ...rows: Node[]) =>
  [...(label ? [h('div', { class: 'gl' }, label)] : []), h('div', { class: 'group' }, ...rows)]

export function settingsPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const { pass } = ctx
  const ext = ctx.opts.host === 'extension'
  const wrap = h('div', { class: 'panel set' })
  const main = h('div', { class: 'set-main' })
  let tab: Tab = panel?.k === 'settings' && panel.tab ? panel.tab : 'general'
    let pinForm: 'none' | 'edit' = 'none'

  const saved = (p: Promise<unknown>) => p.then(() => toast(t('settings.saved')), (e) => toast(ctx.fail(e) || t('settings.failed')))
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => saved(pass.setSetting(k, v))

  const navBtn = (label: string, ic: string, go: () => void, current = false) =>
    h('button', { type: 'button', 'aria-current': current ? 'page' : undefined, onclick: go }, icon(ic, 16), label)
  function nav() {
    const T = (k: Tab, ic: string) => navBtn(t(`settings.nav.${k}`), ic, () => { tab = k; pinForm = 'none'; void draw() }, tab === k)
    return h('nav', { class: 'set-nav', 'aria-label': t('settings.nav.label') },
      h('button', { type: 'button', class: 'back', onclick: () => ctx.go({ k: 'item' }) }, icon('back', 16), t('settings.back')),
      h('div', { class: 'sec' }, t('settings.sec.settings')),
      T('general', 'gear'),
      navBtn(t('settings.nav.account'), 'identity', () => ctx.go({ k: 'account', tab: 'account' })),
      navBtn(t('settings.nav.security'), 'lock', () => ctx.go({ k: 'account', tab: 'security' })),
      navBtn(t('settings.nav.devices'), 'key', () => ctx.go({ k: 'account', tab: 'devices' })),
      h('div', { class: 'sec' }, t('settings.sec.pass')),
      T('autolock', 'clock'),
      T('autofill', 'login'),
      T('data', 'import'))
  }

  async function general(): Promise<Node[]> {
    const [theme, clip] = await Promise.all([pass.getSetting('theme'), pass.getSetting('clipSecs')])
    const cur = { clip }
    setClipSecsGetter(() => cur.clip)
    return [h('h1', {}, t('settings.general.title')), ...group(undefined,
      row('gear', t('settings.theme'), undefined, select(t('settings.theme'), [['system', t('settings.theme.system')], ['light', t('settings.theme.light')], ['dark', t('settings.theme.dark')]], theme,
        (v) => { const th = v as Settings['theme']; applyTheme(th); void set('theme', th) })),
      row('login', t('settings.lang'), undefined, select(t('settings.lang'), [['en', t('settings.lang.en')]], 'en', (v) => void set('lang', v))),
      row('copy', t('settings.clip'), t('settings.clip.sub'), select(t('settings.clip'), CLIPS.map((s): [string, string] => [String(s), clipLabel(s)]), String(clip),
        (v) => { cur.clip = Number(v); void set('clipSecs', Number(v)) })))]
  }

  function pinBox(): HTMLElement {
    const a = h('input', { type: 'password', inputmode: 'numeric', autocomplete: 'new-password', 'aria-label': t('settings.pin.new'), placeholder: t('settings.pin.new') }) as HTMLInputElement
    const b = h('input', { type: 'password', inputmode: 'numeric', autocomplete: 'new-password', 'aria-label': t('settings.pin.again'), placeholder: t('settings.pin.again') }) as HTMLInputElement
    const err = h('div', { class: 'error', role: 'alert' })
    err.hidden = true
    const form = h('form', { class: 'set-pin' }, a, b, err,
      h('div', { class: 'ctl' }, h('button', { class: 'primary', type: 'submit' }, t('settings.pin.save')),
        h('button', { type: 'button', onclick: () => { pinForm = 'none'; void draw() } }, t('settings.pin.cancel'))))
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      const bad = (m: string) => { err.textContent = m; err.hidden = false }
      if (a.value !== b.value) return bad(t('settings.pin.mismatch'))
      try { await pass.setPin(a.value) } catch (e) {
        return bad(/pin_invalid/.test(e instanceof Error ? e.message : String(e)) ? t('settings.pin.invalid') : ctx.fail(e))
      }
      pinForm = 'none'; toast(t('settings.pin.done')); void draw()
    })
    queueMicrotask(() => a.focus())
    return form
  }

  async function autolock(): Promise<Node[]> {
    const [min, ask, info] = await Promise.all([pass.autoLockMinutes(), pass.getSetting('askReveal'), pass.lockInfo()])
    const pinCtl = h('div', { class: 'ctl' },
      h('button', { type: 'button', onclick: () => { pinForm = 'edit'; void draw() } }, info.pin ? t('settings.pin.change') : t('settings.pin.set')),
      ...(info.pin ? [h('button', { type: 'button', onclick: () => void pass.removePin().then(() => { toast(t('settings.pin.removed')); void draw() }, (e) => toast(ctx.fail(e))) }, t('settings.pin.remove'))] : []))
    const pk = toggle(t('settings.passkey'), info.passkey, (on) => {
      pk.disabled = true
      const p = on ? pass.enrollPasskey() : pass.removePasskey()
      p.then(() => toast(t('settings.saved')), (e) => {
        pk.checked = !on
        toast(/passkey_no_prf/.test(e instanceof Error ? e.message : String(e)) ? t('settings.passkey.noprf') : ctx.fail(e))
      }).finally(() => { pk.disabled = false })
    })
    const lockRow = h('div', { class: 'set-row' }, icon('lock', 18), h('div', { class: 'txt' }, h('span', { class: 't' }, t('settings.lockNow'))),
      h('div', { class: 'ctl' }, h('button', { type: 'button', onclick: () => void pass.lock().then(() => ctx.render()) }, t('settings.lockNow'))))
    return [h('h1', {}, t('settings.autolock.title')), ...group(t('settings.autolock.group'),
      row('clock', t('settings.autolock.after'), t('settings.autolock.after.sub'), select(t('settings.autolock.after'), AUTOLOCK.map((m): [string, string] => [String(m), lockLabel(m)]), String(min),
        (v) => void saved(pass.setAutoLockMinutes(Number(v))))),
      row('key', t('settings.pin'), info.pin ? t('settings.pin.on') : t('settings.pin.off'), pinCtl),
      ...(pinForm === 'edit' ? [pinBox()] : []),
      row('identity', t('settings.passkey'), t('settings.passkey.sub'), pk),
      row('eye', t('settings.ask'), t('settings.ask.sub'), toggle(t('settings.ask'), ask, (on) => void set('askReveal', on))),
      lockRow),
    h('p', { class: 'note' }, t('settings.autolock.note'))]
  }

  async function autofill(): Promise<Node[]> {
    const [never, raw] = await Promise.all([pass.neverOfferList(), pass.getSetting(AF) as Promise<unknown>])
    const cur = normAutofill(raw)
    const switches = AF_ROWS.map(([k, ic]) => row(ic, t(`settings.autofill.${k}`), t(`settings.autofill.${k}.sub`),
      toggle(t(`settings.autofill.${k}`), cur[k], (on) => { cur[k] = on; void saved(pass.setSetting(AF, { ...cur } as never)) })))
    const add = h('input', { type: 'text', placeholder: 'example.com', 'aria-label': t('settings.never.site'), autocomplete: 'off' }) as HTMLInputElement
    const addForm = h('form', { class: 'ed-line' }, add, h('button', { type: 'submit' }, t('settings.never.add')))
    addForm.addEventListener('submit', async (ev) => { ev.preventDefault(); if (add.value.trim()) { await pass.setNeverOffer(add.value, true); void draw() } })
    return [h('h1', {}, t('settings.autofill.title')), ...group(t('settings.autofill.group'), ...switches), h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, t('settings.never.title')),
      h('p', { class: 'sub' }, t('settings.never.sub')),
      ...(never.length ? [h('div', { class: 'group' }, ...never.map((s) => h('div', { class: 'row static' }, h('span', { class: 'txt' }, h('span', { class: 't' }, s)),
        iconBtn('trash', t('settings.never.again', { site: s }), async () => { await pass.setNeverOffer(s, false); void draw() }))))] : [h('div', { class: 'empty' }, t('settings.never.none'))]),
      addForm)]
  }

  function data(): Node[] {
    const link = (ic: string, k: string, p: Panel) => h('button', { class: 'row', type: 'button', onclick: () => ctx.go(p) },
      icon(ic, 18), h('span', { class: 'txt' }, h('span', { class: 't' }, t(`settings.data.${k}`)), h('span', { class: 's' }, t(`settings.data.${k}.sub`))))
    return [h('h1', {}, t('settings.data.title')), h('div', { class: 'group' },
      link('import', 'import', { k: 'import' }), link('import', 'export', { k: 'export' }),
      link('sh-heart', 'health', { k: 'health' }), link('sh-plane', 'travel', { k: 'travel' }))]
  }

  const BODY: Record<Tab, () => Promise<Node[]> | Node[]> = { general, autolock, autofill, data }
  let seq = 0
  async function draw() {
    const mine = ++seq
    let body: Node[]
    try { body = await BODY[tab]() } catch (e) { body = [h('div', { class: 'error', role: 'alert' }, ctx.fail(e))] }
    if (mine !== seq) return
    main.replaceChildren(...body)
    wrap.replaceChildren(nav(), main)
  }
  wrap.replaceChildren(nav(), main)
  void draw()
  return wrap
}
