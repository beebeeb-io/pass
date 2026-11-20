// New browser: sign in with another device (QR + code). Signed-in device: Account > Approve a sign-in.
import type { LinkRequest, LinkStart, PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import type { AppOptions, Ctx, Panel } from './ctx.ts'
import { h, icon } from './dom.ts'
import { authShell } from './authshell.ts'
import { pill } from './ui.ts'
import { t } from '../i18n.ts'

const POLL_MS = 2000
const LIFETIME_S = 300
const SVG_NS = 'http://www.w3.org/2000/svg'

const fail = (e: unknown): string => errMessage((e as Error).message) || (e as Error).message || String(e)
const norm = (s: string): string => s.replace(/[^a-z0-9]/gi, '').toUpperCase()
const pretty = (s: string): string => { const n = norm(s).slice(0, 8); return n.length > 4 ? `${n.slice(0, 4)}-${n.slice(4)}` : n }
const mmss = (s: number): string => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`

function deviceName(): string {
  const ua = navigator.userAgent
  const os = /iPhone|iPad/.test(ua) ? 'iOS' : /Android/.test(ua) ? 'Android' : /Mac/.test(ua) ? 'Mac' : /Windows/.test(ua) ? 'Windows' : /Linux/.test(ua) ? 'Linux' : ''
  const browser = /Edg\//.test(ua) ? 'Edge' : /Firefox\//.test(ua) ? 'Firefox' : /Chrome\//.test(ua) ? 'Chrome' : /Safari\//.test(ua) ? 'Safari' : ''
  if (browser && os) return t('link.deviceBrowser', { browser, os })
  return t('link.device', { os: os || 'web' })
}

/** The QR is one SVG path from wasm, drawn through the DOM (no innerHTML). */
function qr(start: LinkStart): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg')
  svg.setAttribute('viewBox', `0 0 ${start.size} ${start.size}`)
  svg.setAttribute('role', 'img')
  svg.setAttribute('aria-label', t('link.qr'))
  const p = document.createElementNS(SVG_NS, 'path')
  p.setAttribute('d', start.qrSvgPath)
  svg.append(p)
  return svg
}

/** A 20px ring that drains as the code runs out. */
function countdownRing(): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg')
  svg.setAttribute('viewBox', '0 0 20 20'); svg.setAttribute('class', 'link-ring'); svg.setAttribute('aria-hidden', 'true')
  for (const cls of ['track', 'arc']) {
    const c = document.createElementNS(SVG_NS, 'circle')
    c.setAttribute('cx', '10'); c.setAttribute('cy', '10'); c.setAttribute('r', '8'); c.setAttribute('class', cls)
    svg.append(c)
  }
  svg.querySelector('.arc')!.setAttribute('stroke-dasharray', String(2 * Math.PI * 8))
  return svg
}
function setRing(svg: SVGSVGElement, frac: number): void {
  svg.querySelector('.arc')!.setAttribute('stroke-dashoffset', String(2 * Math.PI * 8 * (1 - Math.max(0, Math.min(1, frac)))))
}

/** Calls `fn` every `ms` while `el` is in the document; stops by itself once it is gone. */
function every(el: Element, ms: number, fn: () => void): void {
  const id = setInterval(() => { if (!el.isConnected) clearInterval(id); else fn() }, ms)
}

/** Drops the new device's link state in wasm (an approved master key included). Best effort: the host may not expose it yet. */
function cancelLink(pass: PassApi, linkId: string | undefined): void {
  if (!linkId) return
  try { (pass as { linkCancel?: (id: string) => unknown }).linkCancel?.(linkId) } catch { /* nothing to drop */ }
}

export function linkScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, done: () => Promise<void>): void {
  const name = deviceName()
  let current: string | undefined
  /** Leaving the screen (back, sign in another way) or starting a new code ends the current link. */
  const leave = () => { cancelLink(pass, current); current = undefined; void done() }
  const shell = (...kids: (Node | string)[]) => root.replaceChildren(authShell([h('div', { class: 'linkpage' }, ...kids)], { back: { label: t('link.back'), onClick: leave } }))
  const back = () => document.createComment('')
  const useEmail = () => h('button', { class: 'link', type: 'button', onclick: leave }, t('link.useEmail'))
  const asRow = () => h('div', { class: 'link-as' }, icon('laptop', 16), h('b', {}, t('link.askingAs')), h('span', {}, name))

  const start = async (notice?: string) => {
    cancelLink(pass, current); current = undefined
    shell(back(), h('h1', {}, t('link.title')), h('p', { class: 'sub', role: 'status' }, t('link.starting')))
    let s: LinkStart
    try { s = await pass.linkStart(name) } catch (e) {
      shell(back(), h('h1', {}, t('link.title')), h('div', { class: 'error' }, `${t('link.startFailed')} ${fail(e)}`),
        h('button', { class: 'primary', type: 'button', onclick: () => { void start() } }, t('link.newCode')), useEmail())
      return
    }
    current = s.linkId
    waiting(s, notice)
  }

  const waiting = (s: LinkStart, notice?: string) => {
    const left = h('span', {}, '')
    const ring = countdownRing()
    const pl = pill(t('link.waiting'), 'neutral', true)
    const box = h('div', { class: 'link-qr' }, qr(s))
    const newBtn = h('button', { class: 'primary', type: 'button', hidden: true, onclick: () => { void start() } }, icon('gen', 15), ' ', t('link.newCode'))
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    if (notice) { err.textContent = notice; err.removeAttribute('hidden') }
    shell(back(), h('h1', {}, t('link.title')), h('p', { class: 'sub' }, t('link.sub')), err, box,
      h('div', { class: 'link-code', 'aria-label': t('link.code') }, pretty(s.code)),
      h('div', { class: 'link-meta' }, ring, left, pl), asRow(), useEmail(), newBtn)
    const ends = Date.now() + LIFETIME_S * 1000
    let over = false
    const expire = () => {
      over = true
      cancelLink(pass, s.linkId)
      box.classList.add('dim')
      pl.replaceChildren(h('span', { class: 'dot' }), t('link.expired'))
      left.textContent = ''
      err.replaceChildren(h('b', {}, t('link.expiredTitle')), h('br'), t('link.expiredBody'))
      err.removeAttribute('hidden')
      newBtn.removeAttribute('hidden')
    }
    const tick = () => { if (over) return; const r = Math.ceil((ends - Date.now()) / 1000); if (r <= 0) expire(); else { left.textContent = t('link.expires', { time: mmss(r) }); setRing(ring, r / LIFETIME_S) } }
    tick()
    every(box, 1000, tick)
    let busy = false
    every(box, POLL_MS, async () => {
      if (over || busy) return
      busy = true
      try {
        const st = await pass.linkPoll(s.linkId)
        if (!box.isConnected || over) return
        if (st === 'approved') { over = true; approved(s) }
        else if (st === 'denied') { over = true; cancelLink(pass, s.linkId); current = undefined; denied() }
        else if (st === 'expired') expire()
      } catch { /* a missed poll is retried */ } finally { busy = false }
    })
  }

  const denied = () => shell(
    h('div', { class: 'link-center' }, h('span', { class: 'link-big' }, icon('lock', 30)), h('h1', {}, t('link.deniedTitle')), h('p', { class: 'sub' }, t('link.deniedBody'))),
    h('button', { class: 'primary', type: 'button', onclick: () => { void start() } }, t('link.newCode')), useEmail())

  const approved = (s: LinkStart) => {
    const pw = h('input', { type: 'password', autocomplete: 'current-password', required: true })
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    const go = h('button', { class: 'primary', type: 'submit' }, t('link.open'))
    const form = h('form', {}, h('label', {}, t('link.password'), pw), err, go)
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      go.setAttribute('disabled', '')
      go.textContent = t('link.opening')
      try { await pass.linkFinish(s.linkId, pw.value); current = undefined; await done() } catch (e) {
        err.textContent = `${t('link.finishFailed')} ${fail(e)}`
        err.removeAttribute('hidden')
        go.removeAttribute('disabled')
        go.textContent = t('link.open')
      }
    })
    shell(h('div', { class: 'link-center' }, h('span', { class: 'link-big ok' }, '✓'), h('h1', {}, t('link.approvedTitle')), h('p', { class: 'sub' }, t('link.approvedBody'))),
      h('div', { class: 'link-note' }, h('b', {}, t('link.keysTitle')), h('span', {}, t('link.keysBody'))), form)
    pw.focus()
  }

  void opts
  void start()
}

type Stage = { k: 'enter' } | { k: 'review'; req: LinkRequest } | { k: 'done'; name: string } | { k: 'denied'; name: string } | { k: 'expired' }

export function approvePanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const { pass } = ctx
  const wrap = h('div', { class: 'panel approve' })
  let stage: Stage = { k: 'enter' }
  let typed = ''
  let pending: LinkRequest[] = []
  let pendingErr = ''
  let msg = ''

  const when = (r: LinkRequest) => new Date(r.createdAt < 1e12 ? r.createdAt * 1000 : r.createdAt).toLocaleTimeString()
  const set = (s: Stage) => { stage = s; msg = ''; draw() }
  const reload = async () => {
    if (!wrap.isConnected || stage.k !== 'enter') return
    try { pending = await pass.linkPending(); pendingErr = '' } catch (e) { pendingErr = `${t('approve.pendingFailed')} ${fail(e)}` }
    if (stage.k === 'enter' && wrap.isConnected) drawPending()
  }

  const pendingBox = h('div', { class: 'ed-sec' })
  const drawPending = () => {
    pendingBox.replaceChildren(h('div', { class: 'k' }, t('approve.pendingTitle')),
      ...(pendingErr ? [h('div', { class: 'error' }, pendingErr)] : pending.length === 0 ? [h('p', { class: 'sub' }, t('approve.pendingNone'))]
        : [h('div', { class: 'group' }, ...pending.map((r) => h('div', { class: 'row static' },
            h('span', { class: 'txt' }, h('span', { class: 't' }, r.deviceName), h('span', { class: 's' }, when(r))),
            h('button', { type: 'button', onclick: () => set({ k: 'review', req: r }) }, t('approve.pick')))))]))
  }

  const draw = () => {
    if (stage.k === 'enter') {
      const inp = h('input', { class: 'code-in', type: 'text', value: typed, autocomplete: 'off', spellcheck: 'false', maxlength: '9', 'aria-label': t('approve.codeLabel') })
      inp.addEventListener('input', () => { typed = pretty(inp.value); inp.value = typed })
      const err = h('div', { class: 'error', role: 'alert', hidden: !msg }, msg)
      const form = h('form', {}, h('label', {}, t('approve.codeLabel'), inp), h('p', { class: 'sub' }, t('approve.codeHint')), err,
        h('button', { class: 'primary', type: 'submit' }, t('approve.continue')))
      form.addEventListener('submit', async (ev) => {
        ev.preventDefault()
        try { pending = await pass.linkPending() } catch (e) { msg = fail(e); return draw() }
        const c = norm(typed)
        const hits = pending.filter((r) => !r.code || norm(r.code) === c)
        if (c.length !== 8 || hits.length === 0) { msg = t('approve.noMatch'); return draw() }
        const exact = hits.find((r) => r.code && norm(r.code) === c)
        if (exact || hits.length === 1) set({ k: 'review', req: (exact ?? hits[0]) as LinkRequest })
        else { msg = ''; pendingErr = ''; draw() }
      })
      drawPending()
      wrap.replaceChildren(h('h1', {}, t('approve.title')), h('p', { class: 'sub' }, t('approve.sub')), form, pendingBox)
      inp.focus()
    } else if (stage.k === 'review') {
      const req = stage.req
      const code = typed
      const err = h('div', { class: 'error', role: 'alert', hidden: !msg }, msg)
      const ok = h('button', { class: 'primary', type: 'button' }, t('approve.approve'))
      const no = h('button', { type: 'button' }, t('approve.deny'))
      const run = async (fn: () => Promise<void>, after: Stage) => {
        ok.setAttribute('disabled', ''); no.setAttribute('disabled', '')
        try { await fn(); set(after) } catch (e) {
          const m = fail(e)
          if (/expir/i.test(m)) return set({ k: 'expired' })
          msg = /code|mismatch|match/i.test(m) ? t('approve.failed') : m
          ok.removeAttribute('disabled'); no.removeAttribute('disabled')
          err.textContent = msg; err.removeAttribute('hidden')
        }
      }
      ok.addEventListener('click', () => { void run(() => pass.linkApprove(req.linkId, norm(code)), { k: 'done', name: req.deviceName }) })
      no.addEventListener('click', () => { void run(() => pass.linkDeny(req.linkId), { k: 'denied', name: req.deviceName }) })
      const row = (k: string, v: string) => h('div', { class: 'approve-row' }, h('span', {}, k), h('span', { class: 'sub' }, v))
      wrap.replaceChildren(h('div', { class: 'approve-card' }, h('h2', {}, t('approve.reviewTitle', { name: req.deviceName })),
        h('p', { class: 'sub' }, t('approve.reviewSub')), row(t('approve.name'), req.deviceName), row(t('approve.askedAt'), when(req)),
        h('div', { class: 'k' }, t('approve.codeShown')), h('div', { class: 'approve-code' }, code || (req.code ? pretty(req.code) : '')),
        h('div', { class: 'link-note' }, h('span', {}, t('approve.travels'))), err, h('div', { class: 'approve-actions' }, ok, no)))
    } else {
      const s = stage
      const [ic, title, body] = s.k === 'done' ? ['✓', t('approve.doneTitle'), t('approve.doneBody', { name: s.name })]
        : s.k === 'denied' ? ['×', t('approve.deniedTitle'), t('approve.deniedBody', { name: s.name })]
        : ['', t('approve.expiredTitle'), t('approve.expiredBody')]
      typed = ''
      wrap.replaceChildren(h('div', { class: 'approve-card link-center' }, h('span', { class: 'link-big' + (s.k === 'done' ? ' ok' : '') }, s.k === 'expired' ? icon('clock', 30) : ic),
        h('h2', {}, title), h('p', { class: 'sub' }, body),
        h('button', { type: 'button', onclick: () => { stage = { k: 'enter' }; draw(); void reload() } }, t('approve.done')),
        ...(s.k === 'done' ? [h('button', { type: 'button', onclick: () => ctx.go({ k: 'account', tab: 'devices' }) }, t('approve.devices'))] : [])))
    }
  }

  draw()
  void reload()
  every(wrap, 5000, () => { void reload() })
  return wrap
}
