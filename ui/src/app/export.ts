import type { Ctx, Panel } from './ctx.ts'
import { h, icon } from './dom.ts'
import { addCatalog, t } from '../i18n.ts'

addCatalog('en', {
  'export.gen.title': 'Your file password',
  'export.gen.note': 'Store it somewhere safe. Without it the file cannot be opened, and we cannot recover it.',
  'export.gen.copy': 'Copy',
  'export.gen.copied': 'Copied',
  'export.gen.new': 'New passphrase',
  'export.gen.own': 'Use my own password instead',
  'export.gen.use': 'Use a generated passphrase instead',
  'export.own.hint': 'The file key is derived cheaply, so the password must be Strong. Longer is better.',
})

type Format = 'enc' | 'csv'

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

export function exportPanel(ctx: Ctx, _panel?: Panel): HTMLElement {
  const { pass } = ctx
  let format: Format = 'enc'
  let chosen = new Set<string>([ctx.vault.id])
  let filePw = ''
  let own = false // false: the generated passphrase is the file password
  let copied = false
  let acctPw = ''
  let msg = ''
  let isErr = false
  let busy = false
  let seq = 0
  const wrap = h('div', { class: 'panel' })

  const pwField = (label: string, value: string, auto: string, on: (v: string) => void, extra?: (inp: HTMLInputElement) => void) => {
    const inp = h('input', { type: 'password', autocomplete: auto, value, 'aria-label': label })
    inp.addEventListener('input', () => { on(inp.value); extra?.(inp) })
    const eye = h('button', { class: 'ib', type: 'button', title: t('export.show'), 'aria-label': t('export.show'), onclick: () => {
      const shown = inp.getAttribute('type') === 'text'
      inp.setAttribute('type', shown ? 'password' : 'text')
      eye.setAttribute('aria-label', t(shown ? 'export.show' : 'export.hide'))
      eye.replaceChildren(icon(shown ? 'eye' : 'eye-off'))
    } }, icon('eye'))
    return { inp, row: h('label', {}, label, h('div', { class: 'ex-pw' }, inp, eye)) }
  }

  const regen = async () => {
    const mine = ++seq
    try {
      const pw = await pass.generatePassphrase(5, '-', false, false)
      if (mine !== seq || own) return
      filePw = pw; copied = false; draw()
    } catch { own = true; msg = t('export.err.generic'); isErr = true; draw() }
  }

  const draw = () => {
    const seg = h('div', { class: 'ex-seg', role: 'group', 'aria-label': t('export.format') },
      ...(['enc', 'csv'] as Format[]).map((f) => h('button', { type: 'button', 'aria-pressed': String(format === f),
        onclick: () => { format = f; msg = ''; draw() } }, t('export.format.' + f))))
    const vaultList = h('div', { class: 'group ex-vaults', role: 'group', 'aria-label': t('export.vaults') },
      ...ctx.vaults.map((v) => {
        const cb = h('input', { type: 'checkbox', checked: chosen.has(v.id) })
        cb.addEventListener('change', () => { if (cb.checked) chosen.add(v.id); else chosen.delete(v.id) })
        return h('label', {}, cb, v.name)
      }))
    const note = format === 'enc'
      ? h('div', { class: 'ex-note' }, icon('lock'), h('b', {}, t('export.enc.title')), h('span', {}, t('export.enc.body')))
      : h('div', { class: 'ex-note warn', role: 'alert' }, icon('lock'), h('b', {}, t('export.csv.title')), h('span', {}, t('export.csv.body')))
    const kids: (Node | string)[] = [h('h1', {}, t('export.title')), h('p', { class: 'sub' }, t('export.sub')), vaultList, seg, note]
    if (format === 'enc' && !own) {
      if (!filePw) void regen()
      const code = h('code', { class: 'ex-gen', 'aria-label': t('export.gen.title') }, filePw)
      const copy = h('button', { class: 'ib', type: 'button', disabled: !filePw, onclick: () => {
        void navigator.clipboard.writeText(filePw).then(() => { copied = true; draw() }).catch(() => {})
      } }, icon('copy'), ' ', t(copied ? 'export.gen.copied' : 'export.gen.copy'))
      const again = h('button', { class: 'ib', type: 'button', onclick: () => void regen() }, t('export.gen.new'))
      const other = h('button', { class: 'link', type: 'button', onclick: () => { own = true; filePw = ''; seq++; draw() } }, t('export.gen.own'))
      kids.push(h('div', { class: 'group ex-genbox' }, h('b', {}, t('export.gen.title')), code, h('div', { class: 'ex-genrow' }, copy, again),
        h('p', { class: 'ex-hint', role: 'note' }, t('export.gen.note')), other))
    }
    if (format === 'enc' && own) {
      const meter = h('div', { class: 'ex-meter', 'aria-hidden': 'true' }, ...[1, 2, 3, 4].map(() => h('span', { class: 'seg' })))
      const label = h('span', { class: 'ex-strength', role: 'status' })
      const f = pwField(t('export.filepw'), filePw, 'new-password', (v) => { filePw = v }, async (inp) => {
        const mine = ++seq
        if (!inp.value) { meter.className = 'ex-meter'; label.textContent = ''; return }
        const s = await pass.strength(inp.value).catch(() => undefined)
        if (!s || mine !== seq) return
        const score = Math.max(0, Math.min(4, Math.round(s.score)))
        meter.className = 'ex-meter s' + score
        label.textContent = t('export.strength.' + score)
      })
      const back = h('button', { class: 'link', type: 'button', onclick: () => { own = false; filePw = ''; seq++; draw() } }, t('export.gen.use'))
      kids.push(f.row, h('div', { class: 'ex-meterrow' }, meter, label), h('p', { class: 'ex-hint' }, t('export.own.hint')), back)
    }
    const a = pwField(t('export.account'), acctPw, 'current-password', (v) => { acctPw = v })
    kids.push(a.row, h('p', { class: 'ex-hint' }, t('export.account.note')))
    if (msg) kids.push(h('div', { class: isErr ? 'error' : 'okmsg', role: isErr ? 'alert' : 'status' }, msg))
    kids.push(h('button', { class: format === 'csv' ? 'danger' : 'primary', type: 'button', disabled: busy, onclick: () => void run() },
      icon('import'), ' ', busy ? t('export.working') : t('export.go')))
    wrap.replaceChildren(...kids)
  }

  const run = async () => {
    const ids = ctx.vaults.filter((v) => chosen.has(v.id)).map((v) => v.id)
    if (!ids.length) { msg = t('export.err.vaults'); isErr = true; return draw() }
    if (format === 'enc' && !filePw) { msg = t('export.err.filepw'); isErr = true; return draw() }
    if (!acctPw) { msg = t('export.err.account'); isErr = true; return draw() }
    busy = true; msg = ''; draw()
    let bytes: Uint8Array | undefined
    try {
      let token: string
      try { token = await pass.stepUp(acctPw) } catch { throw new Error(t('export.err.stepup')) }
      if (format === 'enc') {
        try { bytes = await pass.exportEncrypted(ids, filePw) } catch (e) {
          throw new Error(/weak/i.test((e as Error).message) ? t('export.err.weak') : t('export.err.generic'))
        }
        download(bytes, t('export.file.enc'), 'application/zip')
      } else {
        try { bytes = await pass.exportCsv(ids, token) } catch { throw new Error(t('export.err.generic')) }
        download(bytes, t('export.file.csv'), 'text/csv')
      }
      bytes = undefined
      filePw = ''; acctPw = ''; copied = false
      msg = t('export.done', { n: ids.length }); isErr = false
    } catch (e) {
      msg = (e as Error).message; isErr = true
      acctPw = ''
    }
    bytes?.fill(0)
    busy = false; draw()
  }
  draw()
  return wrap
}
