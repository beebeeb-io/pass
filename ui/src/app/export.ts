import type { Ctx, Panel } from './ctx.ts'
import { h, icon } from './dom.ts'
import { callout, dialog, field, segmented, strengthMeter } from './ui.ts'
import { t } from '../i18n.ts'
import { CONFIRM_MARK } from '../detect.ts'
import { CONFIRM_AUTOCOMPLETE } from './key-entry.ts'
import { isWrongPassword, tooMany } from '../rate-limit.ts'
import { planNow } from './plan.ts'
import type { PassApi } from '../pass.ts'

type Format = 'enc' | 'csv'

/** field() keeps a hidden role=alert node; give it the role only while it shows a message. */
function quietField(o: Parameters<typeof field>[0]): ReturnType<typeof field> {
  const f = field(o)
  const e = f.el.querySelector<HTMLElement>('.error')
  const sync = () => { if (e?.textContent) e.setAttribute('role', 'alert'); else e?.removeAttribute('role') }
  sync()
  return { el: f.el, setError: (m) => { f.setError(m); sync() } }
}

/** The sentence for a "too many tries" answer, else undefined. */
function limited(e: unknown): string | undefined {
  const line = tooMany(e)
  return line && t('export.err.tooMany', { line })
}

class ExErr extends Error {
  constructor(readonly where: 'file' | 'acct', text: string) { super(text) }
}

/** Hands the bytes to the browser through a blob URL, then revokes it and zeroes the bytes. */
function download(bytes: Uint8Array, name: string, mime: string): void {
  const url = URL.createObjectURL(new Blob([bytes as BlobPart], { type: mime }))
  const a = h('a', { href: url, download: name, class: 'ex-dl', hidden: true })
  document.body.append(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
  bytes.fill(0)
}

export function exportPanel(ctx: Ctx, panel?: Panel): HTMLElement {
  const { pass } = ctx
  let format: Format = panel?.k === 'export' && panel.format ? panel.format : 'enc'
  let which = 'all' // 'all' or one vault id
  let filePw = ''
  let own = false // false: the generated passphrase is the file password
  let copied = false
  let acctPw = ''
  let okMsg = ''
  let dlg: { close(): void } | undefined
  let err: { where: 'file' | 'acct'; text: string } | undefined
  let busy = false
  let seq = 0
  const counts = new Map<string, number>()
  const wrap = h('div', { class: 'panel ex' })

  const loadCounts = () => {
    for (const v of ctx.vaults) {
      void pass.items(v.id).then((rows) => { counts.set(v.id, rows.length); draw() }).catch(() => {})
    }
  }
  const chosenIds = () => (which === 'all' ? ctx.vaults.map((v) => v.id) : ctx.vaults.filter((v) => v.id === which).map((v) => v.id))
  const total = () => {
    const ids = chosenIds()
    return ids.length && ids.every((id) => counts.has(id)) ? ids.reduce((n, id) => n + counts.get(id)!, 0) : undefined
  }

  /** `hidden`: the field's autocomplete while its text is hidden, when that may not stay on a readable field. */
  const eyeBtn = (inp: HTMLInputElement, hidden?: string) => {
    const eye = h('button', { class: 'act', type: 'button', title: t('export.show'), 'aria-label': t('export.show'), onclick: () => {
      const shown = inp.getAttribute('type') === 'text'
      if (hidden) inp.setAttribute('autocomplete', shown ? hidden : 'off')
      inp.setAttribute('type', shown ? 'password' : 'text')
      eye.setAttribute('aria-label', t(shown ? 'export.show' : 'export.hide'))
      eye.replaceChildren(icon(shown ? 'eye' : 'eye-off'))
    } }, icon('eye'))
    return eye
  }

  const openMissing = (lost: Array<{ file: string }>) => {
    const names = lost.map((x) => x.file)
    const n = names.length
    const listed = n === 1 ? names[0]! : n === 2 ? `${names[0]} and ${names[1]}` : n === 3 ? `${names[0]}, ${names[1]} and ${names[2]}` : `${names.slice(0, 3).join(', ')} ${t('plan.missing.more', { n: n - 3 })}`
    dlg = dialog({ title: n === 1 ? t('plan.missing.title1') : t('plan.missing.title', { n }), body: [h('p', { class: 'ex-missing' }, t('plan.missing.body', { names: listed }))],
      actions: [h('button', { class: 'sm ex-missing-ok', type: 'button', onclick: () => dlg?.close() }, t('plan.missing.ok'))], onClose: () => { dlg = undefined } })
  }

  const regen = async () => {
    const mine = ++seq
    try {
      const pw = await pass.generatePassphrase(5, '-', false, false)
      if (mine !== seq || own) return
      filePw = pw; copied = false; draw()
    } catch { own = true; err = { where: 'file', text: t('export.err.generic') }; draw() }
  }

  const draw = () => {
    const vaultSeg = segmented<string>({ label: t('export.vaults'), value: which,
      options: [{ value: 'all', label: t('export.vaults.all') }, ...ctx.vaults.map((v) => ({ value: v.id, label: v.name }))],
      onChange: (v) => { which = v; draw() } })
    const formatSeg = segmented<Format>({ label: t('export.format'), value: format,
      options: [{ value: 'enc', label: t('export.format.enc') }, { value: 'csv', label: t('export.format.csv') }],
      onChange: (f) => { format = f; err = undefined; okMsg = ''; draw() } })
    const note = format === 'enc'
      ? callout({ tone: 'info', icon: 'shield', title: t('export.enc.title'), body: t('export.enc.body') })
      : callout({ tone: 'bad', icon: 'shield', title: t('export.csv.title'), body: t('export.csv.body') })
    note.setAttribute('role', 'note')
    const kids: (Node | string)[] = [h('h1', {}, t('export.title')), h('p', { class: 'sub' }, t('export.sub')), vaultSeg, formatSeg, note]
    if (format === 'enc') {
      if (!own && !filePw) void regen()
      const inp = h('input', { type: 'password', autocomplete: 'new-password', value: filePw, 'aria-label': t('export.filepw') })
      const f = quietField({ label: t('export.filepw'), icon: 'lock', input: inp, actions: [eyeBtn(inp)], error: err?.where === 'file' ? err.text : undefined })
      let meter = strengthMeter(0, '')
      meter.hidden = true
      const rate = async () => {
        const mine = ++seq
        if (!inp.value) { meter.hidden = true; return }
        const s = await pass.strength(inp.value).catch(() => undefined)
        if (!s || mine !== seq) return
        const score = Math.max(0, Math.min(4, Math.round(s.score))) as 0 | 1 | 2 | 3 | 4
        const next = strengthMeter(score, t('export.strength.' + score))
        meter.replaceWith(next); meter = next
      }
      inp.addEventListener('input', () => { filePw = inp.value; err = undefined; f.setError(); void rate() })
      kids.push(f.el, meter)
      if (filePw) void rate()
      if (!own) {
        const copy = h('button', { class: 'sm', type: 'button', disabled: !filePw, onclick: () => {
          void navigator.clipboard.writeText(filePw).then(() => { copied = true; draw() }).catch(() => {})
        } }, icon('copy'), ' ', t(copied ? 'export.gen.copied' : 'export.gen.copy'))
        const again = h('button', { class: 'sm', type: 'button', onclick: () => void regen() }, t('export.gen.new'))
        const other = h('button', { class: 'link', type: 'button', onclick: () => { own = true; filePw = ''; seq++; draw() } }, t('export.gen.own'))
        kids.push(h('div', { class: 'ex-genrow' }, copy, again), h('p', { class: 'ex-hint', role: 'note' }, t('export.gen.note')), other)
      } else {
        const back = h('button', { class: 'link', type: 'button', onclick: () => { own = false; filePw = ''; seq++; draw() } }, t('export.gen.use'))
        kids.push(h('p', { class: 'ex-hint' }, t('export.own.hint')), back)
      }
    }
    // The existing password: see key-entry.ts for this autocomplete.
    const ainp = h('input', { type: 'password', autocomplete: CONFIRM_AUTOCOMPLETE, [CONFIRM_MARK]: true, value: acctPw, 'aria-label': t('export.account') })
    ainp.addEventListener('input', () => { acctPw = ainp.value; if (err?.where === 'acct') { err = undefined; a.setError() } })
    const a = quietField({ label: t('export.account'), icon: 'lock', input: ainp, actions: [eyeBtn(ainp, CONFIRM_AUTOCOMPLETE)], hint: t('export.account.note'),
      error: err?.where === 'acct' ? err.text : undefined })
    kids.push(a.el)
    if (okMsg) kids.push(h('div', { class: 'okmsg', role: 'status' }, okMsg))
    const n = total()
    kids.push(h('button', { class: 'primary', type: 'button', disabled: busy, onclick: () => void run() },
      icon('download'), ' ', busy ? t('export.working') : n === undefined ? t('export.go') : t('export.go.n', { n })))
    wrap.replaceChildren(...kids)
  }

  const run = async () => {
    if (!chosenIds().length && !(ctx.vaults.length === 0 && (await planNow(pass))?.state === 'offline')) { err = { where: 'acct', text: t('export.err.vaults') }; return draw() }
    if (format === 'enc' && !filePw) { err = { where: 'file', text: t('export.err.filepw') }; return draw() }
    if (!acctPw) { err = { where: 'acct', text: t('export.err.account') }; return draw() }
    busy = true; err = undefined; okMsg = ''; draw()
    let bytes: Uint8Array | undefined
    try {
      let token: string
      try { token = await pass.stepUp(acctPw) } catch (e) {
        // Only a refused password is called wrong; no connection and the like are not.
        const wrong = isWrongPassword(e)
        throw new ExErr('acct', limited(e) ?? t(wrong ? 'export.err.stepup' : 'export.err.generic'))
      }
      let ids = chosenIds()
      if ((await planNow(pass))?.state === 'offline') {
        let all: Awaited<ReturnType<PassApi['openExport']>>
        try { all = await pass.openExport(token) } catch (e) { throw new ExErr('acct', limited(e) ?? t('export.err.generic')) }
        if (!ctx.vaults.length) { ctx.vaults = all; loadCounts() }
        ids = which === 'all' ? all.map((v) => v.id) : all.filter((v) => v.id === which).map((v) => v.id)
      }
      if (!ids.length) throw new ExErr('acct', t('export.err.vaults'))
      if (format === 'enc') {
        // The account password goes along: a vault with the "Beebeeb Pass" entry is only exported for it.
        try { bytes = await pass.exportEncrypted(ids, filePw, acctPw) } catch (e) {
          const m = (e as Error).message
          const slow = limited(e)
          if (slow) throw new ExErr('acct', slow)
          throw /weak/i.test(m) ? new ExErr('file', t('export.err.weak'))
            : new ExErr('acct', t(/confirm_required/.test(m) ? 'export.err.confirm' : /wrong_password/.test(m) ? 'export.err.stepup' : 'export.err.generic'))
        }
        download(bytes, t('export.file.enc'), 'application/octet-stream')
      } else {
        try { bytes = await pass.exportCsv(ids, token) } catch (e) { throw new ExErr('acct', limited(e) ?? t('export.err.generic')) }
        download(bytes, t('export.file.csv'), 'text/csv')
      }
      bytes = undefined
      // A generated passphrase stays: it opens the file just made, and Copy must still copy that one.
      if (own) filePw = ''
      acctPw = ''
      okMsg = ids.length === 1 ? t('export.done.one') : t('export.done', { n: ids.length })
      let left = 0; for (const id of ids) left += (await pass.unread?.(id).catch(() => 0)) ?? 0
      const behind = left === 1 ? t('export.unread1') : left ? t('export.unread', { n: left }) : ''
      if (behind) okMsg += ' ' + behind
      if (format === 'enc') {
        const lost = await pass.exportMissing().catch(() => [])
        if (lost.length) { okMsg = behind; openMissing(lost) }
      }
    } catch (e) {
      err = e instanceof ExErr ? { where: e.where, text: e.message } : { where: 'acct', text: t('export.err.generic') }
      acctPw = ''
    }
    bytes?.fill(0)
    busy = false; draw()
  }
  loadCounts()
  draw()
  return wrap
}
