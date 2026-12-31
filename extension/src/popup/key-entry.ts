// The "Beebeeb Pass" entry in the popup (frames PE-G01 to PE-G04b). Its words and saved password arrive blank; the worker
// gives them only for the account password, every time, and they live here only while they are on screen: Hide, Back,
// a lock, a changed item and leaving the window drop them. No Edit, Send or Fill.
import { usageKey } from '../../../ui/src/list.ts'
import { t } from '../../../ui/src/i18n.ts'
import { tooMany } from '../../../ui/src/rate-limit.ts'
import { alsoStored, lockedLine, storedExtras } from '../../../ui/src/app/key-entry.ts'
import { copyText } from '../../../ui/src/app/clipboard.ts'
import { icon as uiIcon } from '../../../ui/src/app/dom.ts'
import { fmtDate, plainError } from '../../../ui/src/app/format.ts'
import { readablePassword } from '../../../ui/src/app/pwtext.ts'
import { copyField } from '../../../ui/src/app/ui.ts'
import type { Item, ItemRow, KeyEntrySecrets } from '../../../ui/src/pass.ts'
import { pass, h, icon, show, toast, track, st, armClear, markBad } from './common.ts'
import { adoptCss, lkField, lockStyles } from './auth.ts'
import { render } from './router.ts'

const CSS = `
.pe-head-tile { width: 56px; height: 56px; border-radius: 15px; flex: none; display: grid; place-items: center; background: var(--cp-bg); box-shadow: var(--cp-sh); color: var(--ink-2); }
.pe-entry > .cf, .pe-entry > .pe-warn { flex: none; }
.cf .vl.pe-dots { font-size: 17px; letter-spacing: 3px; }
.cf.pe-words { display: block; padding: 0 12px 12px 14px; cursor: default; }
.pe-words-h { display: flex; align-items: center; gap: 12px; height: 50px; }
.pe-words-h > .ic { color: var(--ink-3); flex: none; }
.pe-words-h .lb { flex: 1; margin: 0; }
.pe-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 6px; }
.pe-word { display: flex; align-items: baseline; gap: 6px; min-width: 0; padding: 6px 8px; border-radius: 8px; background: var(--cp-bg); font: 500 13px var(--mono); }
.pe-word i { font-style: normal; font-weight: 400; font-size: 11.5px; width: 16px; flex: none; color: var(--ink-3); }
.pe-warn.pe-quiet { display: flex; gap: 12px; align-items: center; padding: 11px 14px; border-radius: 12px; background: light-dark(transparent, oklch(1 0 0 / .05)); font-size: 13px; line-height: 1.35; color: var(--ink-2); }
.pe-warn.pe-quiet .ic { flex: none; }
.pe-entry .pw { font-size: 15px; }
.pe-entry .cf button.cf-btn.pe-hide { color: var(--ink); }
.cf.pe-static, .cf.pe-static:hover { cursor: default; background: var(--well); }
.pe-confirm { display: flex; flex-direction: column; gap: 16px; padding-top: 24px; }
.pe-confirm h1 { margin: 0; font-size: 22px; line-height: 28px; text-align: center; }
.pe-confirm p { margin: 6px 0 0; font-size: 13.5px; line-height: 19px; text-align: center; color: var(--ink-3); }
.pe-confirm > div:first-child { margin-bottom: 6px; }
.pe-confirm .lk-form { gap: 16px; }
.pe-confirm > p { font-size: 13px; }
`

const WARNING = "Beebeeb can't read this, but anyone with these 12 words can open everything."
const DOTS = '\u2022'.repeat(16)
/** The entry's fields this screen draws by name; the two secrets are never taken from the item. */
const KNOWN = new Set(['Master key', 'Earlier master key', 'Email', 'Password', 'API base', 'User ID', 'Created'])
/** Kinds whose value is never drawn on this screen. */
const SECRET = new Set<string>(['hidden', 'pin', 'otp', 'ssh_private'])

/** The lock screen's red banner, with the shield these screens are drawn with. */
const alertBanner = (text: string) => h('div', { class: 'lk-banner', role: 'alert' }, icon('shield-alert', 16), h('span', {}, text))
/** The server's host, as shown and as copied. */
const hostOf = (url: string) => { try { return new URL(url).host || url } catch { return url } }

type Want = 'show' | 'words' | 'password'
/** The one open entry screen; opening another (or this one again) drops what it held. */
let dispose: (() => void) | undefined
// The entry opened from the sign-out question's link: its first screen is the confirm card (PE-G02).
let asked: { vaultId: string; itemId: string } | undefined
export function askKeyEntryOnOpen(vaultId: string, itemId: string): void { asked = { vaultId, itemId } }

export function keyEntryScreen(vaultId: string, row: ItemRow, back: () => void, o?: { confirm?: boolean }) {
  dispose?.()
  const fromSignOut = asked?.vaultId === vaultId && asked?.itemId === row.id
  asked = undefined
  const askFirst = o?.confirm ?? fromSignOut
  lockStyles(); adoptCss(CSS)
  track('item', vaultId, row.id)
  let r = row
  let secrets: KeyEntrySecrets | undefined
  let turn = 0 // a confirmation that answers after the person moved on shows nothing
  let confirming = false
  let asking = false // a password is on its way to the worker
  let vaultName = ''
  let own = true // until the vault list says whose vault this is; the line for an own vault is true in both
  let marker: HTMLElement | undefined

  const withheld = (name: string) => (Array.isArray((r.item as Item & { bb_withheld?: unknown }).bb_withheld) ? ((r.item as Item & { bb_withheld: string[] }).bb_withheld).includes(name) : false)
  const value = (name: string) => r.item.fields.find((f) => f.name === name)?.value ?? ''

  const drop = () => { turn++; secrets = undefined }
  /** Out of sight: the window or tab went to the background. A check still running ends on the hidden entry. */
  const hide = () => { if (secrets || asking) { drop(); draw() } }
  const onVisibility = () => { if (document.visibilityState === 'hidden') hide() }
  const win = typeof window === 'undefined' ? undefined : window
  win?.addEventListener?.('blur', hide)
  win?.addEventListener?.('pagehide', hide)
  document.addEventListener?.('visibilitychange', onVisibility)
  // A lock from anywhere (auto-lock, the desktop app, the shortcut) takes the screen with it.
  const timer = setInterval(() => {
    if (marker && marker.isConnected === false) return stop()
    if (!secrets && !confirming) return
    void pass.state().then((s) => { if (s !== 'unlocked' && marker?.isConnected !== false) { stop(); return render() } }).catch(() => undefined)
  }, 1000)
  const stop = () => {
    drop()
    clearInterval(timer)
    win?.removeEventListener?.('blur', hide)
    win?.removeEventListener?.('pagehide', hide)
    document.removeEventListener?.('visibilitychange', onVisibility)
  }
  dispose = stop
  const leave = () => { stop(); back() }

  const used = () => void pass.recordUse(vaultId, r.id, usageKey(r.item), Date.now())
  const put = async (text: string, label: string, secret: boolean) => {
    try { await copyText(pass, text, label, secret) } catch { toast('Could not copy'); throw new Error('copy') }
    armClear(text, secret)
    used()
  }

  const backButton = (on: () => void) => h('button', { class: 'ib back', type: 'button', title: 'Back', 'aria-label': 'Back', onclick: on }, icon('back'))
  const btn = (name: string, label: string, on: () => void) =>
    h('button', { class: 'cf-btn', type: 'button', title: label, 'aria-label': label, onclick: (e: Event) => { e.stopPropagation(); on() } }, uiIcon(name, 17))
  const eye = (label: string) => {
    if (!secrets) return btn('eye', `Show ${label}`, () => confirm('show'))
    const hideBtn = btn('eye-off', `Hide ${label}`, () => { drop(); draw() })
    hideBtn.classList.add('pe-hide')
    return hideBtn
  }

  const plain = (ic: string, label: string, text: string) => copyField({ icon: ic, label, value: text, onCopy: () => put(text, label, false) })
  /** A hidden secret: copy and eye both ask first. */
  const masked = (ic: string, label: string, want: Want) => {
    // The throw keeps the field from saying "Copied": nothing is until the password was right.
    const el = copyField({ icon: ic, label, value: DOTS, onCopy: async () => { confirm(want); throw new Error('confirm') } })
    el.querySelector('.vl')?.classList.add('pe-dots')
    el.append(eye(label.toLowerCase()))
    return el
  }
  const wordsField = () => {
    if (!secrets) return masked('key', 'Master key', 'words')
    return wordsBox('Master key', secrets.words)
  }
  /** Words on screen, with their own copy and Hide. */
  const wordsBox = (label: string, words: string) => h('div', { class: 'cf pe-words' },
    h('div', { class: 'pe-words-h' }, uiIcon('key', 18), h('div', { class: 'lb' }, label),
      btn('copy', `Copy ${label}`, () => void put(words, label, true).catch(() => undefined)), eye(label.toLowerCase())),
    h('div', { class: 'pe-grid' }, ...words.split(/\s+/).filter(Boolean).map((w, i) => h('span', { class: 'pe-word' }, h('i', {}, String(i + 1)), w))))
  /** Hidden, the earlier words have no copy: Show, or a click on the row, asks for the password. */
  const earlierFields = (): HTMLElement[] => {
    const label = t('item.key.earlier')
    if (secrets) return secrets.earlier.length ? [...secrets.earlier.map((w) => wordsBox(label, w)), h('p', { class: 'sub' }, t('item.key.earlierNote'))] : []
    const el = h('div', { class: 'cf', onclick: () => confirm('show') }, uiIcon('key', 18),
      h('div', { class: 'col' }, h('div', { class: 'lb' }, label), h('div', { class: 'vl pe-dots' }, DOTS)), eye(label.toLowerCase()))
    return [el]
  }
  const passwordField = () => {
    const password = secrets?.password
    if (!password) return masked('lock', 'Password', 'password')
    const el = copyField({ icon: 'lock', label: 'Password', value: password, mono: true, onCopy: () => put(password, 'Password', true) })
    el.querySelector('.vl')?.replaceChildren(readablePassword(password))
    el.append(eye('password'))
    return el
  }

  function draw() {
    confirming = asking = false
    st.onEsc = leave
    const it = r.item
    const rows: Node[] = []
    if (withheld('Master key')) {
      rows.push(wordsField(), secrets
        ? h('div', { class: 'pe-warn' }, alertBanner(WARNING))
        : h('div', { class: 'pe-warn pe-quiet' }, icon('shield-alert', 18), h('span', {}, WARNING)))
    }
    const locked = lockedLine(it, own)
    if (locked) rows.push(h('p', { class: 'sub' }, locked))
    if (withheld('Earlier master key')) rows.push(...earlierFields())
    if (value('Email')) rows.push(plain('mail', 'Email', value('Email')))
    if (withheld('Password')) rows.push(passwordField())
    if (value('API base')) rows.push(plain('globe', 'Server', hostOf(value('API base'))))
    if (value('User ID')) rows.push(plain('user', 'User ID', value('User ID')))
    // What an older app added to the entry stays readable.
    // A setup key of a code, a PIN or a private key is only named, in the line below.
    const added = it.fields.filter((f) => f.value && !KNOWN.has(f.name))
    for (const f of added) if (!SECRET.has(f.kind)) rows.push(plain('user', f.name, f.value))
    for (const u of it.urls) rows.push(plain('globe', 'Website', u))
    if (it.notes) rows.push(plain('note', 'Notes', it.notes))
    const also = alsoStored(it, [...added.filter((f) => SECRET.has(f.kind)).map((f) => f.name), ...(it.sections ?? []).flatMap((s) => s.fields).filter((f) => f.value).map((f) => f.name), ...storedExtras(it)])
    if (also) rows.push(h('p', { class: 'sub' }, also))
    const created = fmtDate(value('Created') || it.created)
    if (created) rows.push(h('div', { class: 'cf pe-static' }, uiIcon('calendar', 18),
      h('div', { class: 'col' }, h('div', { class: 'lb' }, 'Created'), h('div', { class: 'vl' }, created))))
    marker = h('div', { class: 'head detail' }, h('span', { class: 'pe-head-tile' }, uiIcon('user', 26)),
      h('div', {}, h('h1', {}, it.title), h('span', { class: 'sub' }, vaultName ? `Account, ${vaultName}` : 'Account')))
    const scrolled = (document.querySelector?.('.screen.pe-entry, #app > .screen') as HTMLElement | null)?.scrollTop ?? 0
    show(h('div', { class: 'bar' }, backButton(leave)), marker, ...rows)
    const screen = marker.parentElement
    screen?.classList.add('pe-entry')
    if (screen && scrolled) screen.scrollTop = scrolled
    st.openDetail = {
      vaultId, id: r.id, back: leave,
      refresh: (next) => {
        const same = JSON.stringify(next.item) === JSON.stringify(r.item)
        if (same && next.revision === r.revision) return
        if (same && confirming) { r = next; return } // only stored again: the question stays, with what was typed
        r = next; drop(); draw()
      },
    }
  }

  /** "Confirm it's you". `show` shows both; `words` / `password` copy that one without showing anything. */
  function confirm(want: Want) {
    drop()
    confirming = true
    const hasWords = withheld('Master key') || withheld('Earlier master key'), hasPassword = withheld('Password')
    const [why, label] = want === 'words' ? ['copy your master key', 'Copy master key']
      : want === 'password' ? ['copy your saved password', 'Copy password']
      : hasWords && hasPassword ? ['show your master key and saved password', 'Show both']
      : hasPassword ? ['show your saved password', 'Show password']
      : ['show your master key', 'Show master key']
    const nothing = want === 'show' ? 'Nothing was shown.' : 'Nothing was copied.'
    const input = h('input', { type: 'password', autocomplete: 'current-password', autofocus: '' })
    const box = lkField('Account password', input, 'lock', true)
    const err = h('div', { hidden: '' })
    const go = h('button', { class: 'lk-go', type: 'submit' }, label)
    const bad = (on: boolean) => { markBad(input, on); markBad(box, on) }
    input.addEventListener('input', () => bad(false))
    const form = h('form', { class: 'lk-form' }, err, box, go)
    const cancel = () => { input.value = ''; drop(); draw() }
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      const password = input.value
      if (!password || go.hasAttribute('disabled')) return
      go.setAttribute('disabled', '')
      asking = true
      const mine = ++turn
      try {
        if (!pass.revealKeyEntry) throw new Error('This item cannot be opened here.')
        const got = await pass.revealKeyEntry(vaultId, r.id, password)
        if (mine !== turn) return
        input.value = ''
        if (want === 'show') { secrets = got; return draw() }
        const text = want === 'words' ? got.words : got.password ?? ''
        draw()
        if (text) await put(text, want === 'words' ? 'Master key' : 'Password', true).catch(() => undefined)
      } catch (e) {
        if (mine !== turn) return
        asking = false
        const m = (e as Error).message ?? ''
        // The session ended: the lock screen says so.
        if (/\b401\b|session_ended|^locked$/i.test(m)) { stop(); return render() }
        const limited = tooMany(m)
        const text = /wrong_password/.test(m) ? `Incorrect password. ${nothing}`
          : limited ? limited
          : m === 'server' ? "Beebeeb can't check your password right now. Try again in a minute."
          : plainError(e)
        err.replaceChildren(alertBanner(text)); err.removeAttribute('hidden')
        bad(true)
        go.removeAttribute('disabled')
        input.focus()
      }
    })
    st.onEsc = cancel
    show(h('div', { class: 'bar' }, backButton(cancel)),
      h('div', { class: 'pe-confirm' },
        h('div', {}, h('h1', {}, "Confirm it's you"), h('p', {}, `Enter your account password to ${why}.`)),
        form,
        h('p', {}, "Asked every time. Your PIN doesn't work here.")))
    marker = form
    input.focus?.()
  }

  draw()
  if (askFirst && withheld('Master key')) confirm('show')
  void pass.vaults().then((all) => {
    const vault = all.find((v) => v.id === vaultId)
    if (!vault || marker?.isConnected === false) return
    vaultName = vault.name
    own = vault.role === 'owner'
    if (!confirming) draw()
  }).catch(() => undefined)
}
