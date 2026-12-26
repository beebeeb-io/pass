// New browser: sign in with another device (QR + code). Signed-in device: Account > Sign in a new device.
import type { LinkRequest, LinkStart, PassApi } from '../pass.ts'
import { errMessage } from '../pass.ts'
import { tooMany } from '../rate-limit.ts'
import type { AppOptions, Ctx, Panel } from './ctx.ts'
import { h, icon, toast } from './dom.ts'
import { plainError } from './format.ts'
import { authShell } from './authshell.ts'
import { dialog, field, pill } from './ui.ts'
import { t } from '../i18n.ts'
import jsQR from '../vendor/jsQR.js'

const POLL_MS = 2000
const LIFETIME_S = 300
const SVG_NS = 'http://www.w3.org/2000/svg'

const fail = (e: unknown): string => tooMany(e) ?? (errMessage((e as Error).message) || (e as Error).message || String(e))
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

/** `anon`: the new browser has no sign-in at all (the sign-in screen's "another device"); the approver's device signs it in and
 *  unlocks it. Without it the link belongs to a signed-in (locked) session and the password seals the key (phrase screen). */
export function linkScreen(root: HTMLElement, pass: PassApi, opts: AppOptions, done: () => Promise<void>, anon = false): void {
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
    try { s = await (anon ? pass.linkStartAnon(name) : pass.linkStart(name)) } catch (e) {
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
    const compare = h('div', { class: 'link-compare', role: 'status', hidden: true })
    if (notice) { err.textContent = notice; err.removeAttribute('hidden') }
    shell(back(), h('h1', {}, t('link.title')), h('p', { class: 'sub' }, t('link.sub')), err, box,
      h('div', { class: 'link-codes' },
        h('div', { class: 'link-codebox' }, h('span', { class: 'sub' }, t('link.code')), h('div', { class: 'link-code', 'aria-label': t('link.code') }, pretty(s.code))),
        ...(s.pairingCode ? [h('div', { class: 'link-codebox' }, h('span', { class: 'sub' }, t('link.pairing')), h('div', { class: 'link-code link-pairing', 'aria-label': t('link.pairing') }, s.pairingCode))] : [])),
      compare, h('div', { class: 'link-meta' }, ring, left, pl), asRow(), useEmail(), newBtn)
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
        if (anon && compare.hidden) {
          const sc = await pass.linkShortCode(s.linkId).catch(() => undefined)
          if (sc && box.isConnected) { compare.replaceChildren(h('span', { class: 'sub' }, t('link.compare')), h('b', { class: 'mono' }, sc)); compare.removeAttribute('hidden') }
        }
        const st = await pass.linkPoll(s.linkId)
        if (!box.isConnected || over) return
        if (st === 'approved') { over = true; if (anon) opening(s); else approved(s) }
        else if (st === 'denied') { over = true; cancelLink(pass, s.linkId); current = undefined; denied() }
        else if (st === 'expired') expire()
      } catch { /* a missed poll is retried */ } finally { busy = false }
    })
  }

  const denied = () => shell(
    h('div', { class: 'link-center' }, h('span', { class: 'link-big' }, icon('lock', 30)), h('h1', {}, t('link.deniedTitle')), h('p', { class: 'sub' }, t('link.deniedBody'))),
    h('button', { class: 'primary', type: 'button', onclick: () => { void start() } }, t('link.newCode')), useEmail())

  /** Anonymous link, approved: the session and the key arrive over the link; nothing to type. */
  const opening = (s: LinkStart) => {
    shell(h('div', { class: 'link-center' }, h('span', { class: 'link-big ok' }, '✓'), h('h1', {}, t('link.approvedTitle')), h('p', { class: 'sub', role: 'status' }, t('link.opening'))))
    void (async () => {
      try { const warn = await pass.linkFinishDevice(s.linkId); current = undefined; if (warn) toast(warn); await done() } catch (e) {
        cancelLink(pass, s.linkId); current = undefined
        shell(h('h1', {}, t('link.title')), h('div', { class: 'error', role: 'alert' }, `${t('link.finishFailedAnon')} ${fail(e)}`),
          h('button', { class: 'primary', type: 'button', onclick: () => { void start() } }, t('link.newCode')), useEmail())
      }
    })()
  }

  const approved = (s: LinkStart) => {
    const pw = h('input', { type: 'password', autocomplete: 'current-password', required: true })
    const err = h('div', { class: 'error', role: 'alert', hidden: true })
    const go = h('button', { class: 'primary', type: 'submit' }, t('link.open'))
    const form = h('form', {}, h('label', {}, t('link.password'), pw), err, go)
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      go.setAttribute('disabled', '')
      go.textContent = t('link.opening')
      try { const warn = await pass.linkFinish(s.linkId, pw.value); current = undefined; if (warn) toast(warn); await done() } catch (e) {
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

type Stage = { k: 'enter' } | { k: 'wait'; claim: { linkId: string; deviceName: string; createdAt: number } } | { k: 'pick'; reqs: LinkRequest[] } | { k: 'review'; req: LinkRequest } | { k: 'done'; name: string } | { k: 'denied'; name: string } | { k: 'expired' }

/** Optional facts the API may return about a request; only those present are shown. */
type Facts = LinkRequest & { country?: string; ip?: string; ipAddress?: string; app?: string; appName?: string; shortCode?: string }

/** Reads a QR from a video frame: the browser's BarcodeDetector where it has one, else the vendored jsQR on a canvas. */
export function qrReader(): (v: HTMLVideoElement) => Promise<string | undefined> {
  const BD = (globalThis as { BarcodeDetector?: new (o: { formats: string[] }) => { detect(v: HTMLVideoElement): Promise<{ rawValue: string }[]> } }).BarcodeDetector
  const det = BD ? new BD({ formats: ['qr_code'] }) : undefined
  let canvas: HTMLCanvasElement | undefined
  return async (v) => {
    if (det) { const hit = (await det.detect(v).catch(() => []))[0]; if (hit?.rawValue) return hit.rawValue }
    if (!v.videoWidth || !v.videoHeight) return undefined
    const k = Math.min(1, 720 / v.videoWidth)
    const w = Math.round(v.videoWidth * k), hh = Math.round(v.videoHeight * k)
    canvas ??= document.createElement('canvas')
    canvas.width = w; canvas.height = hh
    const g = canvas.getContext('2d', { willReadFrequently: true })
    if (!g) return undefined
    g.drawImage(v, 0, 0, w, hh)
    return jsQR(g.getImageData(0, 0, w, hh).data, w, hh, { inversionAttempts: 'attemptBoth' })?.data || undefined
  }
}

/** Reads a QR with the camera (getUserMedia; the camera is asked for only when this runs, from a tap). Calls `found` with its text and
 *  stops; `stop` ends the camera. Returns null when the browser has no camera API; a refused camera calls `fail`: the typed field stays the way in. */
export function scanner(found: (text: string) => void, fail: (msg: string) => void): { el: HTMLElement; stop: () => void } | null {
  if (!navigator.mediaDevices?.getUserMedia) return null
  const video = h('video', { class: 'scan-video', playsinline: true, muted: true, 'aria-label': t('approve.scanLabel') }) as HTMLVideoElement
  let stream: MediaStream | undefined
  let live = true
  const stop = () => { live = false; stream?.getTracks().forEach((x) => x.stop()); video.srcObject = null; el.remove() }
  const el = h('div', { class: 'scan' }, video, h('div', { class: 'sub scan-hint', role: 'status' }, t('approve.scanning')))
  const read = qrReader()
  void (async () => {
    try {
      stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' } })
    } catch (e) {
      const denied = /NotAllowed|Security|Permission/i.test((e as Error)?.name ?? '')
      stop(); return fail(t(denied ? 'approve.denied' : 'approve.noCamera'))
    }
    try {
      if (!live) return stream.getTracks().forEach((x) => x.stop())
      video.srcObject = stream
      await video.play()
      while (live && video.isConnected) {
        const text = await read(video).catch(() => undefined)
        if (text) { stop(); return found(text) }
        await new Promise((r) => setTimeout(r, 200))
      }
    } catch { stop(); fail(t('approve.noCamera')) }
  })()
  return { el, stop }
}

/** The approver's card: a dialog over the current view. The panel itself is an empty placeholder in the detail column. */
export function approvePanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const { pass } = ctx
  const wrap = h('div', { class: 'panel approve', hidden: true })
  let stage: Stage = { k: 'enter' }
  let typed = ''
  let linked = ''
  let msg = ''
  let waitSeq = 0
  let cam: { stop: () => void } | undefined
  let closed = false

  const when = (r: LinkRequest) => new Date(r.createdAt < 1e12 ? r.createdAt * 1000 : r.createdAt).toLocaleTimeString()
  const set = (s: Stage) => { cam?.stop(); cam = undefined; waitSeq++; stage = s; msg = ''; draw() }
  const dlgFail = (e: unknown) => plainError(new Error(errMessage((e as Error).message) || (e as Error).message))

  const dlg = dialog({ title: t('approve.title'), body: [], actions: [], onClose: () => { if (!closed) { closed = true; if (wrap.isConnected) ctx.go({ k: 'item' }) } } })
  const card = dlg.el.querySelector('.dlg') as HTMLElement
  const titleEl = card.querySelector('.dlg-title') as HTMLElement
  const body = card.querySelector('.dlg-body') as HTMLElement
  const foot = h('div', { class: 'dlg-foot' })
  card.append(foot)
  const finish = () => { closed = true; dlg.close() }

  const paint = (title: string, nodes: Node[], actions: HTMLElement[]) => {
    titleEl.textContent = title
    body.replaceChildren(...nodes)
    foot.replaceChildren(...actions); foot.hidden = !actions.length
  }

  const draw = () => {
    if (!card.isConnected) return
    if (stage.k === 'enter') {
      const inp = h('input', { class: 'code-in', type: 'text', value: typed, autocomplete: 'off', spellcheck: 'false', maxlength: '9' })
      inp.addEventListener('input', () => { typed = pretty(inp.value); inp.value = typed })
      const fld = field({ label: t('approve.codeLabel'), input: inp, hint: t('approve.codeHint') })
      const lk = h('input', { class: 'code-in link-in', type: 'text', value: linked, autocomplete: 'off', spellcheck: 'false', placeholder: t('approve.linkPlaceholder') }) as HTMLInputElement
      lk.addEventListener('input', () => { linked = lk.value })
      const lkf = field({ label: t('approve.linkLabel'), input: lk, hint: t('approve.linkHint') })
      const camHost = h('div', { class: 'scan-host' })
      const camBtn = h('button', { class: 'sm', type: 'button', onclick: () => {
        if (cam) { cam.stop(); cam = undefined; return }
        const sc = scanner((text) => { linked = text; cam = undefined; draw() }, (m) => { cam = undefined; msg = m; draw() })
        if (!sc) { msg = t('approve.noCamera'); return draw() }
        cam = sc; camHost.append(sc.el)
      } }, icon('smartphone', 15), ' ', t('approve.scan'))
      const err = h('div', { class: 'error', role: 'alert', hidden: !msg }, msg)
      const go = h('button', { class: 'primary', type: 'submit' }, t('approve.continue'))
      const form = h('form', { class: 'approve-form' }, h('p', { class: 'sub' }, t('approve.sub')), lkf.el, h('div', { class: 'scan-row' }, camBtn), camHost, fld.el, err, h('div', { class: 'approve-go' }, go))
      form.addEventListener('submit', async (ev) => {
        ev.preventDefault()
        if (linked.trim()) {
          // A new device with no sign-in (its QR or pairing code): answer it with the typed code, then wait for its short code.
          if (norm(typed).length !== 8) { msg = t('approve.noMatch'); return draw() }
          try { set({ k: 'wait', claim: await pass.linkClaim(linked.trim(), norm(typed)) }) } catch (e) {
            const m = fail(e)
            msg = /404|not.?found|expir|no longer|pairing/i.test(m) ? t('approve.noMatch') : /proven|key_proof|master_key|403|forbidden/i.test(m) ? t('approve.unproven') : dlgFail(e)
            draw()
          }
          return
        }
        let pending: LinkRequest[]
        try { pending = await pass.linkPending() } catch (e) { msg = dlgFail(e); return draw() }
        const c = norm(typed)
        const hits = pending.filter((r) => !r.code || norm(r.code) === c)
        if (c.length !== 8 || hits.length === 0) { msg = t('approve.noMatch'); return draw() }
        const exact = hits.find((r) => r.code && norm(r.code) === c)
        if (exact || hits.length === 1) set({ k: 'review', req: (exact ?? hits[0]) as LinkRequest })
        else set({ k: 'pick', reqs: hits })
      })
      paint(t('approve.title'), [form], [])
      inp.focus()
    } else if (stage.k === 'wait') {
      const claim = stage.claim
      const mine = waitSeq
      const poll = async () => {
        if (mine !== waitSeq || closed) return
        try {
          const r = await pass.linkAnonReview(claim.linkId, norm(typed))
          if (mine !== waitSeq) return
          if (r) return set({ k: 'review', req: { linkId: claim.linkId, deviceName: r.deviceName || claim.deviceName, createdAt: claim.createdAt, code: norm(typed), shortCode: r.shortCode } as LinkRequest })
        } catch (e) {
          if (mine !== waitSeq) return
          void e
          return set({ k: 'expired' })
        }
        setTimeout(() => { void poll() }, 1500)
      }
      void poll()
      paint(t('approve.title'), [h('div', { class: 'link-center' }, h('p', { class: 'sub', role: 'status' }, t('approve.waiting', { name: claim.deviceName })))],
        [h('button', { type: 'button', onclick: () => { void pass.linkDeny(claim.linkId).catch(() => undefined); finish() } }, t('approve.deny'))])
    } else if (stage.k === 'pick') {
      const rows = stage.reqs.map((r) => h('button', { class: 'approve-row approve-pick', type: 'button', onclick: () => set({ k: 'review', req: r }) },
        h('span', {}, r.deviceName), h('span', { class: 'sub' }, `${t('approve.askedAt')} ${when(r)}`)))
      paint(t('approve.title'), [h('p', { class: 'sub' }, t('approve.pickSub')), h('div', { class: 'group approve-rows' }, ...rows)],
        [h('button', { type: 'button', onclick: () => set({ k: 'enter' }) }, t('approve.back'))])
    } else if (stage.k === 'review') {
      const req = stage.req as Facts
      const err = h('div', { class: 'error', role: 'alert', hidden: !msg }, msg)
      const ok = h('button', { class: 'primary', type: 'button' }, t('approve.approve'))
      const no = h('button', { type: 'button' }, t('approve.deny'))
      const run = async (fn: () => Promise<void>, after: Stage) => {
        ok.setAttribute('disabled', ''); no.setAttribute('disabled', '')
        try { await fn(); set(after) } catch (e) {
          const m = fail(e)
          if (/expir/i.test(m)) return set({ k: 'expired' })
          if (/confirmation_failed|mismatch|\bauth\b(?!.*master_key)/i.test(m)) {
            // Core already denied the link, so there is nothing left to approve: offer Close only.
            err.textContent = t('approve.cancelled'); err.removeAttribute('hidden')
            ok.setAttribute('disabled', ''); no.setAttribute('disabled', '')
            const x = h('button', { class: 'primary', type: 'button', onclick: finish }, t('approve.close'))
            ok.replaceWith(x); no.remove()
            return
          }
          msg = /code|match/i.test(m) ? t('approve.failed') : t('approve.tryAgain')
          ok.removeAttribute('disabled'); no.removeAttribute('disabled')
          err.textContent = msg; err.removeAttribute('hidden')
        }
      }
      ok.addEventListener('click', () => { void run(() => pass.linkApprove(req.linkId, norm(typed || req.code || '')), { k: 'done', name: req.deviceName }) })
      no.addEventListener('click', () => { void run(() => pass.linkDeny(req.linkId), { k: 'denied', name: req.deviceName }) })
      const row = (k: string, v: string, mono = false) => h('div', { class: 'approve-row' }, h('span', { class: 'sub' }, k), h('span', { class: mono ? 'mono' : '' }, v))
      const group = (title: string, rows: HTMLElement[]) => rows.length ? h('div', { class: 'approve-group' }, h('div', { class: 'k' }, title), h('div', { class: 'group approve-rows' }, ...rows)) : null
      const measured = [req.country ? row(t('approve.country'), req.country) : null, (req.ip ?? req.ipAddress) ? row(t('approve.network'), (req.ip ?? req.ipAddress)!) : null, row(t('approve.askedAt'), when(req))].filter(Boolean) as HTMLElement[]
      const reported = [row(t('approve.name'), req.deviceName), (req.app ?? req.appName) ? row(t('approve.app'), (req.app ?? req.appName)!) : null].filter(Boolean) as HTMLElement[]
      const code = pretty(req.code || typed)
      const nodes = [h('p', { class: 'sub' }, t('approve.reviewSub')), group(t('approve.measured'), measured), group(t('approve.reported'), reported),
        h('div', { class: 'approve-group' }, h('div', { class: 'k' }, req.shortCode ? t('approve.shortShown') : t('approve.codeShown')), h('div', { class: 'approve-code' }, req.shortCode ?? code)), err].filter(Boolean) as Node[]
      paint(t('approve.reviewTitle', { name: req.deviceName }), nodes, [no, ok])
    } else {
      const s = stage
      const [ic, title, text] = s.k === 'done' ? ['✓', t('approve.doneTitle'), t('approve.doneBody', { name: s.name })]
        : s.k === 'denied' ? ['×', t('approve.deniedTitle'), t('approve.deniedBody', { name: s.name })]
        : ['', t('approve.expiredTitle'), t('approve.expiredBody')]
      const nodes = [h('div', { class: 'link-center' }, h('span', { class: 'link-big' + (s.k === 'done' ? ' ok' : '') }, s.k === 'expired' ? icon('clock', 30) : ic), h('p', { class: 'sub' }, text))]
      const doneBtn = h('button', { class: 'primary', type: 'button', onclick: finish }, t('approve.done'))
      paint(title, nodes, [...(s.k === 'done' ? [h('button', { type: 'button', onclick: () => { finish(); ctx.go({ k: 'account', tab: 'devices' }) } }, t('approve.devices'))] : []), doneBtn])
    }
  }

  draw()
  const watch = setInterval(() => {
    if (!wrap.isConnected) { clearInterval(watch); closed = true; dlg.close() } else if (!card.isConnected) closed = true
  }, 2000)
  return wrap
}
