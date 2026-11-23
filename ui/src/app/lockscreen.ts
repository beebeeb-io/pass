// Lock screen (PM-02, 02b, 02c, 02d) and the post-unlock offer (PM-01d / 01e), web means: password, 6-digit PIN, passkey.
// Every check is a PassApi call; nothing secret is held here beyond the digits being typed.
import type { PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import type { LockInfo } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { authScreen } from './auth.ts'
import { h, icon, lockup } from './dom.ts'
import { callout, dialog } from './ui.ts'
import { OFFER_SNOOZE, OFFER_SNOOZE_MS } from '../pass/settings.ts'
import type { SettingKey } from '../pass/types.ts'
import { t } from '../i18n.ts'

type Done = () => Promise<void>
/** The offer shows once per page load (reload locks, so this is "after an unlock, not on every lock"). */
let offered = false

/** Passkey offers need the browser API in this page; without it nothing passkey shows. */
export const passkeysSupported = (): boolean => typeof PublicKeyCredential !== 'undefined'
/** The user closed the system prompt: no state change, no error. */
export const isPasskeyCancel = (e: unknown): boolean => e instanceof Error && e.name === 'NotAllowedError'
/** This authenticator or browser cannot unlock (no PRF / not supported): fall back to the PIN suggestion. */
export const isPasskeyNoPrf = (e: unknown): boolean => /passkey_no_prf|NotSupported|unavailable/i.test(errName(e))
/** What the "Unlock faster" offer shows: the passkey copy and button, or after no_prf the PIN suggestion only (PM-01e). */
export const offerView = (passkeyAvailable: boolean, noPrf: boolean) => {
  const passkey = passkeyAvailable && passkeysSupported() && !noPrf
  return { passkey }
}

const errName = (e: unknown): string => (e instanceof Error ? e.name + ':' + e.message : String(e))
const isPinGone = (e: unknown): boolean => e instanceof Error && (e.message === 'pin_gone')
const isEnded = (e: unknown): boolean => e instanceof Error && (e.message === 'session_ended')
const pinLeft = (e: unknown): number | undefined => {
  if (!(e instanceof Error) || e.message !== 'pin_wrong') return undefined
  const n = (e as Error & { attemptsLeft?: number }).attemptsLeft
  return typeof n === 'number' ? n : 0
}
const say = (e: unknown): string => {
  const raw = (e as Error)?.message ?? String(e)
  if (/offline|network|failed to fetch/i.test(raw)) return t('lockscreen.offline')
  return errMessage(raw) || raw
}

/** "Unlock with Beebeeb Pass desktop": only when paired and the app answers; the op is missing on the web, so nothing shows there. */
async function desktopButton(pass: PassApi, finish: () => Promise<void>): Promise<Node[]> {
  if (!pass.desktopStatus || !pass.unlockWithDesktop) return []
  const st = await pass.desktopStatus().catch(() => undefined)
  if (!st?.host || !st.paired || (st.app !== 'open' && st.app !== 'locked')) return []
  const msg = h('p', { class: 'sub', role: 'status' })
  const btn = h('button', { class: 'alt', type: 'button' }, icon('lock', 16), t('lockscreen.desktop'))
  btn.addEventListener('click', async () => {
    btn.setAttribute('disabled', ''); msg.textContent = t('lockscreen.desktopWait')
    try { await pass.unlockWithDesktop!(); await finish() } catch (e) {
      btn.removeAttribute('disabled')
      { const m = (e as Error)?.message; msg.textContent = m === 'app_closed' ? t('lockscreen.desktopClosed') : m === 'own_session_unopened' ? t('lockscreen.desktopSignIn') : t('lockscreen.desktopFailed') }
    }
  })
  return [btn, msg]
}

/** Six one-digit boxes: type to advance, Backspace to step back, paste a whole PIN. */
export function pinBoxes(onFull: (pin: string) => void) {
  const boxes = Array.from({ length: 6 }, (_, i) => h('input', {
    class: 'pin-box', type: 'password', inputmode: 'numeric', maxlength: '1', autocomplete: 'off',
    'aria-label': t('lockscreen.pinDigit', { n: i + 1 }),
  }))
  const value = () => boxes.map((b) => b.value).join('')
  const mark = () => boxes.forEach((b) => b.classList.toggle('filled', b.value !== ''))
  const fill = (from: number, digits: string) => {
    let i = from
    for (const d of digits.slice(0, 6 - from)) boxes[i++]!.value = d
    mark()
    boxes[Math.min(i, 5)]!.focus()
    if (value().length === 6) onFull(value())
  }
  boxes.forEach((b, i) => {
    b.addEventListener('input', () => {
      boxes.forEach((x) => x.removeAttribute('aria-invalid'))
      const d = b.value.replace(/\D/g, '')
      b.value = ''
      if (d) fill(i, d); else mark()
    })
    b.addEventListener('keydown', (ev) => {
      if (ev.key === 'Backspace' && b.value === '' && i > 0) { boxes[i - 1]!.value = ''; boxes[i - 1]!.focus(); mark() }
      if (ev.key === 'ArrowLeft' && i > 0) boxes[i - 1]!.focus()
      if (ev.key === 'ArrowRight' && i < 5) boxes[i + 1]!.focus()
    })
    b.addEventListener('paste', (ev) => {
      ev.preventDefault()
      fill(0, (ev.clipboardData?.getData('text') ?? '').replace(/\D/g, ''))
    })
  })
  const el = h('div', { class: 'pin-row', role: 'group', 'aria-label': t('lockscreen.pinLabel') }, ...boxes)
  return {
    el,
    clear() { boxes.forEach((b) => { b.value = '' }); mark(); boxes[0]!.focus() },
    bad() { boxes.forEach((b) => b.setAttribute('aria-invalid', 'true')) },
    focus() { boxes[0]!.focus() },
    disable(on: boolean) { boxes.forEach((b) => { b.disabled = on }) },
  }
}

const note = (kind: 'bad' | 'info', title: string, body: string, _live = true) => callout({ tone: kind, icon: 'info', title, body })

let extHost = false
/** Password field with a lock icon and the "Password" placeholder (PM-02). */
const pwField = (input: HTMLInputElement): HTMLElement => {
  input.setAttribute('placeholder', t('lockscreen.password'))
  return h('div', { class: 'lock-field' }, h('span', { class: 'lock-field-ic', 'aria-hidden': 'true' }, icon('lock', 14)), input)
}

function shell(root: HTMLElement, title: string, sub: string, reason: string | undefined, ...body: Node[]) {
  document.querySelectorAll('.toast').forEach((el) => el.remove()) // a Settings toast must not outlive the unlock (V6-08)
  root.replaceChildren(h('div', { class: 'lock-screen' }, h('div', { class: 'auth lock-group' }, lockup({ size: 44 }),
    h('h1', {}, title), h('p', { class: 'sub' }, sub), ...(reason ? [h('p', { class: 'sub lock-reason' }, reason)] : []),
    h('div', { class: 'lock-card' }, ...body))))
}
const reasonText = (r?: 'travel' | 'reload') => r === 'travel' ? t('lockscreen.reasonTravel') : r === 'reload' && !extHost ? t('lockscreen.reasonReload') : undefined
/** Label above the password field (PM-02). */
const pwLabel = () => h('label', { class: 'lock-label', for: 'lock-pw' }, t('lockscreen.password'))

/** L1-02: after a sign-in, phrase restore or recovery ended unlocked, show the same once-per-page "Unlock faster" offer a
 *  password unlock shows (no PIN, no passkey, session not ended). Call after the app has rendered. */
export async function offerAfterSignIn(pass: PassApi): Promise<void> {
  if (offered) return
  try {
    if ((await pass.state()) !== 'unlocked') return
    const info = await pass.lockInfo()
    if (info.pin || info.passkey || info.sessionEnded) return
    offered = true
    void lockOffer(pass, !!info.passkeyAvailable)
  } catch { /* no offer */ }
}

export function lockScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, done: Done): void {
  dismissOffer()
  extHost = opts.host === 'extension' // a reload does not lock in the extension, so the web sentence is hidden there
  void draw(root, pass, opts, done, {})
}

interface Flash { kind?: 'passkey' | 'wrong' | 'pin-gone'; pinLeft?: number; usePassword?: boolean }

async function draw(root: HTMLElement, pass: PassApi, opts: AppOptions, done: Done, flash: Flash): Promise<void> {
  const info = await pass.lockInfo().catch((): LockInfo => ({ pin: false, passkey: false, passkeyAvailable: false, attempts: 0, waitUntilMs: 0, sessionEnded: false }))
  const ended = info.sessionEnded || flash.kind === 'pin-gone'
  const signOut = h('button', { class: 'link', type: 'button', onclick: async () => { await pass.signOut(); await done() } }, t('lockscreen.signOut'))
  const finish = async (fromPassword: boolean) => {
    await done()
    if (fromPassword && !offered && !info.pin && !info.passkey && !ended) {
      offered = true
      // `info` was read while locked, where availability cannot be probed: ask again now the session is unlocked.
      const live = await pass.lockInfo().catch(() => info)
      void lockOffer(pass, !!live.passkeyAvailable)
    }
  }

  // ---- session ended / PIN gone: full sign-in (PM-02d) ----
  if (ended) {
    const email = await pass.email()
    const pw = h('input', { id: 'lock-pw', type: 'password', autocomplete: 'current-password', 'aria-label': t('lockscreen.password') })
    const err = h('div', { class: 'error', hidden: true, role: 'alert' })
    const go = h('button', { class: 'primary', type: 'submit' }, t('lockscreen.signIn'))
    const form = h('form', { class: 'lock-card', autocomplete: 'on' }, h('input', { type: 'hidden', name: 'username', autocomplete: 'username', value: email }),
      pwLabel(), pwField(pw), err, go)
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      go.setAttribute('disabled', '')
      try {
        if ((await pass.unlock(pw.value)) === 'second_factor') return authScreen(root, pass, opts, '2fa', '', done)
        await done()
      } catch (e) { err.textContent = say(e); err.removeAttribute('hidden'); go.removeAttribute('disabled') }
    })
    shell(root, t('lockscreen.title'), t('lockscreen.sub'), reasonText(info.lockReason),
      flash.kind === 'pin-gone' ? note('bad', t('lockscreen.pinGoneTitle'), t('lockscreen.pinGoneBody')) : note('info', t('lockscreen.endedTitle'), `${t('lockscreen.endedBody')} Your last change was not saved.`, false),
      form, h('div', { class: 'lock-links' }, signOut))
    pw.focus()
    return
  }

  const desktop = await desktopButton(pass, () => finish(false))
  const passkeyBtn = () => h('button', { class: 'alt', type: 'button', onclick: tryPasskey }, icon('key', 16), t('lockscreen.passkey'))
  async function tryPasskey() {
    try { await pass.unlockWithPasskey(); await finish(false) } catch (e) {
      if (isPasskeyCancel(e)) return // cancelled: stay on the screen, no banner
      if (isPinGone(e) || isEnded(e)) return draw(root, pass, opts, done, {})
      await draw(root, pass, opts, done, { kind: 'passkey', usePassword: flash.usePassword })
    }
  }

  // ---- PIN (PM-02 default when a PIN is set) ----
  if (info.pin && !flash.usePassword) {
    const box = pinBoxes(async (pin) => {
      box.disable(true)
      try { await pass.unlockWithPin(pin); await finish(false) } catch (e) {
        if (isPinGone(e)) return draw(root, pass, opts, done, { kind: 'pin-gone' })
        if (isEnded(e)) return draw(root, pass, opts, done, {})
        const left = pinLeft(e)
        box.disable(false); box.clear(); box.bad()
        msg.replaceChildren(left != null
          ? note('bad', t('lockscreen.pinWrong'), left === 1 ? t('lockscreen.pinLeft1') : t('lockscreen.pinLeft', { n: left }))
          : note('bad', t('lockscreen.pinFailed'), say(e)))
      }
    })
    const msg = h('div', {})
    if (flash.kind === 'passkey') msg.append(note('bad', t('lockscreen.passkeyFailed'), t('lockscreen.passkeyFailedBody')))
    shell(root, t('lockscreen.title'), t('lockscreen.sub'), reasonText(info.lockReason), msg, ...desktop, box.el, h('p', { class: 'sub' }, t('lockscreen.pinHint')),
      ...(info.passkey && info.passkeyAvailable && passkeysSupported() ? [passkeyBtn()] : []),
      h('div', { class: 'lock-links' },
        h('button', { class: 'link', type: 'button', onclick: () => void draw(root, pass, opts, done, { usePassword: true }) }, t('lockscreen.usePassword')), signOut))
    box.focus()
    return
  }

  // ---- password (PM-02, 02b, 02c) with core's back-off ----
  const pw = h('input', { id: 'lock-pw', type: 'password', autocomplete: 'current-password', 'aria-label': t('lockscreen.password') })
  const go = h('button', { class: 'primary', type: 'submit' }, t('lockscreen.unlock'))
  const msg = h('div', {})
  const form = h('form', { class: 'lock-card' }, pwLabel(), pwField(pw), go)
  let timer: ReturnType<typeof setInterval> | undefined
  const wait = () => {
    const s = Math.ceil((info.waitUntilMs - Date.now()) / 1000)
    if (s > 0 && form.isConnected) {
      go.setAttribute('disabled', ''); pw.setAttribute('disabled', '')
      msg.replaceChildren(note('bad', t('lockscreen.wait'), t('lockscreen.waitBody', { s })))
      return true
    }
    if (timer) clearInterval(timer)
    timer = undefined
    go.removeAttribute('disabled'); pw.removeAttribute('disabled')
    return false
  }
  if (flash.kind === 'passkey') msg.append(note('bad', t('lockscreen.passkeyFailed'), t('lockscreen.passkeyFailedBody')))
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    if (wait()) return
    go.setAttribute('disabled', ''); go.textContent = t('lockscreen.unlocking')
    try {
      if ((await pass.unlock(pw.value)) === 'second_factor') return authScreen(root, pass, opts, '2fa', '', done)
      await finish(true)
    } catch (e) {
      if (isEnded(e)) return draw(root, pass, opts, done, {})
      go.removeAttribute('disabled'); go.textContent = t('lockscreen.unlock'); pw.value = ''
      const next = await pass.lockInfo().catch(() => info)
      info.waitUntilMs = next.waitUntilMs
      msg.replaceChildren(note('bad', t('lockscreen.wrongPassword'), say(e) && !/wrong|invalid|password/i.test(say(e)) ? say(e) : t('lockscreen.wrongPasswordBody')))
      if (wait()) timer ??= setInterval(wait, 1000)
      else pw.focus()
    }
  })
  shell(root, t('lockscreen.title'), t('lockscreen.sub'), reasonText(info.lockReason), msg, ...desktop, form, ...(info.passkey && info.passkeyAvailable && passkeysSupported() ? [passkeyBtn()] : []),
    h('div', { class: 'lock-links' },
      ...(info.pin ? [h('button', { class: 'link', type: 'button', onclick: () => void draw(root, pass, opts, done, {}) }, t('lockscreen.usePin'))] : []), signOut))
  if (wait()) timer = setInterval(wait, 1000)
  else pw.focus()
}

let banner: HTMLElement | undefined
let bannerTimer: ReturnType<typeof setInterval> | undefined
let bannerWatch: MutationObserver | undefined
let pinDlg: { close(): void } | undefined
/** Remove the offer card (and any open PIN dialog) once the vault is no longer unlocked. */
export function dismissOffer(): void {
  banner?.remove(); banner = undefined
  bannerWatch?.disconnect(); bannerWatch = undefined
  pinDlg?.close(); pinDlg = undefined
  if (bannerTimer) clearInterval(bannerTimer)
  bannerTimer = undefined
}

const snoozeKey = OFFER_SNOOZE as SettingKey
const snoozedUntil = async (pass: PassApi): Promise<number> => {
  try { return Number(await pass.getSetting(snoozeKey)) || 0 } catch { return 0 }
}

/** PM-01d/e: after a password unlock the vault list opens at once; this is a compact dismissible card in the list, after the chips. */
export async function lockOffer(pass: PassApi, passkeyAvailable = false): Promise<void> {
  dismissOffer()
  if ((await snoozedUntil(pass)) > Date.now()) return
  const err = h('div', { class: 'error', hidden: true, role: 'alert' })
  const fail = (e: unknown) => { err.textContent = say(e); err.removeAttribute('hidden') }
  const card = h('aside', { class: 'lock-offer-banner', role: 'region', 'aria-label': t('lockscreen.offerPinTitle') })
  const close = () => dismissOffer()
  const notNow = () => { void pass.setSetting(snoozeKey, (Date.now() + OFFER_SNOOZE_MS) as never).catch(() => {}); close() }
  const pinFlow = (opener: HTMLElement) => {
    let first = ''
    const perr = h('div', { class: 'error', hidden: true, role: 'alert' })
    const pfail = (e: unknown) => { perr.textContent = say(e); perr.removeAttribute('hidden') }
    const hint = h('p', { class: 'sub' }, t('lockscreen.pinHint'))
    const step = h('p', { class: 'lock-label' }, t('lockscreen.pinNew'))
    const box = pinBoxes(async (pin) => {
      perr.setAttribute('hidden', '')
      if (!first) { first = pin; box.clear(); step.textContent = t('lockscreen.pinAgain'); return }
      if (pin !== first) { first = ''; box.clear(); step.textContent = t('lockscreen.pinNew'); pfail(new Error(t('lockscreen.pinMismatch'))); return }
      box.disable(true)
      try { await pass.setPin(pin); pinDlg?.close(); pinDlg = undefined; close() } catch (e) { box.disable(false); box.clear(); first = ''; step.textContent = t('lockscreen.pinNew'); pfail(e) }
    })
    const cancel = h('button', { class: 'link sm', type: 'button' }, t('lockscreen.notNow'))
    const d = dialog({ title: t('lockscreen.offerSetPin'), body: [h('div', { class: 'lock-offer-pin' }, step, box.el, hint, perr)], actions: [cancel], focusFirst: box.el.querySelector('input') as HTMLElement,
      onClose: () => { pinDlg = undefined; try { opener.focus() } catch { /* gone */ } } })
    cancel.addEventListener('click', () => d.close())
    pinDlg = d
  }
  let noPrf = false
  let noAuth = false
  const paint = () => {
    const v = offerView(passkeyAvailable, noPrf)
    const setPin = h('button', { class: 'primary sm', type: 'button' }, t('lockscreen.offerSetPin'))
    setPin.addEventListener('click', () => pinFlow(setPin))
    card.replaceChildren(h('span', { class: 'tile lock-offer-tile', 'aria-hidden': 'true' }, icon('key', 16)),
      h('div', { class: 'lock-offer-text' }, h('b', {}, t('lockscreen.offerPinTitle')), h('span', {}, t('lockscreen.offerShort')),
        ...(noAuth ? [h('div', { class: 'error', role: 'status' }, t('lockscreen.offerNoAuth'))] : [])),
      h('div', { class: 'lock-offer-actions' }, setPin,
        ...(v.passkey ? [h('button', { class: 'sm', type: 'button', onclick: () => void passkey() }, icon('key', 14), t('lockscreen.offerPasskey'))] : []),
        h('button', { class: 'link sm', type: 'button', onclick: notNow }, t('lockscreen.notNow'))), err)
  }
  const passkey = async () => {
    err.setAttribute('hidden', '')
    const t0 = performance.now()
    try { await pass.enrollPasskey(); close() } catch (e) {
      if (isPasskeyCancel(e)) { if (performance.now() - t0 < 300) { noAuth = true; paint() } return } // instant NotAllowedError: no authenticator, no prompt shown
      if (isPasskeyNoPrf(e)) { noPrf = true; paint() } else fail(e)
    }
  }
  paint()
  banner = card
  // First child of the list body (it follows the chips and takes the rows' own width); itemlist redraws the body, so re-attach when it does.
  const place = () => {
    const body = document.querySelector('.listcol .il > .il-body')
    if (body) { if (body.firstElementChild !== card) body.prepend(card) } else if (!card.isConnected) (document.querySelector('.listcol') ?? document.body).append(card)
  }
  place()
  const host = document.querySelector('.listcol')
  if (host) { bannerWatch = new MutationObserver(() => { if (!card.isConnected || card.parentElement?.classList.contains('il-body') !== true || card.parentElement.firstElementChild !== card) place() }); bannerWatch.observe(host, { childList: true, subtree: true }) }
  bannerTimer = setInterval(() => { void pass.state().then((st) => { if (st !== 'unlocked') dismissOffer() }).catch(() => {}) }, 1500)
}
