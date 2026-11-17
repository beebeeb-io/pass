// The full-tab vault app. Pure UI over a PassApi: no chrome.* calls here, so the web vault can mount the same code
// with its own PassApi. Host-only things (opening tabs, storage) belong to the entry file and the pass.ts adapter.
import { AUTOLOCK_CHOICES, DEFAULT_GEN, chipKinds, errMessage, filterItems, groupByLetter, GROUP_LABEL, groupCode, subtitle, TYPE_LABEL } from '../pass.ts'
import type { GenOptions, ImportFormat, ImportPreview, Item, ItemRow, ItemType, PassApi, Vault } from '../pass.ts'
import { blankItem, CONFLICT_MSG } from '../edit.ts'
import { pickBlock } from './pick.ts'
import { h, icon, iconBtn, lockup, tile, toast } from './dom.ts'
import { genLengthOk, IMPORT_FORMATS, importLine, strengthLabel } from './model.ts'

type Kind = ItemType | 'all' | 'codes'
type Panel = { k: 'item' } | { k: 'edit'; row?: ItemRow; type: ItemType } | { k: 'generator' } | { k: 'import' } | { k: 'settings' }

export function mountApp(root: HTMLElement, pass: PassApi) {
  let stopWatch: (() => void) | undefined
  const show = (...n: Node[]) => root.replaceChildren(...n)
  const fail = (e: unknown) => errMessage((e as Error).message) || (e as Error).message

  // ---- sign-in / unlock ----
  function authScreen(kind: 'sign-in' | 'unlock' | 'phrase' | '2fa', email = '') {
    const err = h('div', { class: 'error', hidden: true })
    const inp = (attrs: Record<string, any>) => h('input', attrs)
    const em = inp({ type: 'email', autocomplete: 'username', value: email, readonly: kind === 'unlock' })
    const pw = inp({ type: 'password', autocomplete: 'current-password' })
    const phrase = h('textarea', { rows: '3', autocomplete: 'off', spellcheck: 'false' })
    const code = inp({ type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code' })
    const go = h('button', { class: 'primary', type: 'submit' }, kind === 'sign-in' ? 'Sign in' : kind === '2fa' ? 'Verify' : 'Unlock')
    const fields = kind === 'phrase' ? [h('label', {}, 'Recovery phrase', phrase), h('label', {}, 'Password', pw)]
      : kind === '2fa' ? [h('label', {}, 'Code', code)]
      : [h('label', {}, 'Email', em), h('label', {}, 'Password', pw)]
    const form = h('form', { class: 'auth-form' }, ...fields, err, go)
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault()
      go.setAttribute('disabled', '')
      try {
        if (kind === 'phrase') await pass.unlockWithPhrase(phrase.value, pw.value)
        else if (kind === '2fa') await pass.verifySecondFactor(code.value.trim())
        else if ((await (kind === 'sign-in' ? pass.signIn(em.value.trim(), pw.value) : pass.unlock(pw.value))) === 'second_factor') return authScreen('2fa')
        await render()
      } catch (e) {
        err.textContent = fail(e)
        err.removeAttribute('hidden')
        go.removeAttribute('disabled')
      }
    })
    const titles = { 'sign-in': 'Sign in', unlock: 'Pass is locked', phrase: 'Unlock this device', '2fa': 'Two-step check' }
    const subs = {
      'sign-in': 'Use your Beebeeb account. Same password, same recovery phrase.',
      unlock: 'Enter your password to unlock your vaults.',
      phrase: 'Enter your 12-word recovery phrase once. It is sealed on this device under your password, so later you only need the password.',
      '2fa': 'Enter the 6-digit code from your app, or a backup code.',
    }
    show(h('div', { class: 'auth' }, lockup(),
      h('span', { class: 'locktile' }, icon('lock', 34)), h('h1', {}, titles[kind]), h('p', { class: 'sub' }, subs[kind]), form,
      ...(kind === 'sign-in' ? [] : [h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Use another account')])))
    ;(kind === 'phrase' ? phrase : kind === '2fa' ? code : kind === 'unlock' ? pw : em).focus()
  }

  // ---- the vault ----
  async function vaultApp() {
    let vaults: Vault[]
    try { vaults = await pass.vaults() } catch (e) {
      return show(h('div', { class: 'auth' }, lockup(), h('div', { class: 'error' }, fail(e)), h('button', { onclick: () => void render() }, 'Try again')))
    }
    if (!vaults.length) return show(h('div', { class: 'auth' }, lockup(), h('div', { class: 'empty' }, 'No vaults yet. Create your first one in the Beebeeb app.')))

    let vault = vaults[0]!
    let rows: ItemRow[] = []
    let kind: Kind = 'all'
    let q = ''
    let sel: string | undefined
    let panel: Panel = { k: 'item' }
    let loadErr = ''
    const revealed = new Set<string>()
    // While locked (auto-lock, popup Lock, sign-out) drop every decrypted row and show the locked view; touch() only
    // while unlocked, so a page that shows nothing never keeps the session alive.
    const idle = () => void pass.touch()
    const watch = async () => {
      let s: string
      try { s = await pass.state() } catch { return }
      if (s === 'unlocked') return
      stopWatch?.(); rows = []; sel = undefined; revealed.clear(); q = ''
      await render()
    }

    const load = async () => {
      try { rows = await pass.items(vault.id); loadErr = '' } catch (e) {
        if (/locked/i.test((e as Error).message)) return void render()
        loadErr = fail(e)
      }
      if (sel && !rows.some((r) => r.id === sel)) sel = undefined
    }
    await load()

    const side = h('nav', { class: 'side', 'aria-label': 'Vaults and categories' })
    const listCol = h('section', { class: 'listcol', 'aria-label': 'Items' })
    const detail = h('main', { class: 'detail' })
    const search = h('input', { type: 'search', placeholder: 'Search Pass', 'aria-label': 'Search' })
    search.addEventListener('input', () => { q = search.value; drawList() })
    show(h('div', { class: 'app' }, side, h('div', { class: 'cols' }, listCol, detail)))
    root.addEventListener('pointerdown', idle)
    root.addEventListener('keydown', idle)
    const poll = setInterval(() => void watch(), 2000)
    stopWatch = () => { clearInterval(poll); root.removeEventListener('pointerdown', idle); root.removeEventListener('keydown', idle); stopWatch = undefined }

    const go = (p: Panel) => { panel = p; drawDetail(); drawSide() }
    const select = (id: string) => { sel = id; revealed.clear(); panel = { k: 'item' }; drawList(); drawDetail(); drawSide() }
    const current = () => rows.find((r) => r.id === sel)

    function drawSide() {
      const kinds = chipKinds(rows) as Kind[]
      if (rows.some((r) => r.item.totp)) kinds.push('codes')
      const label = (k: Kind) => (k === 'all' ? 'All items' : k === 'codes' ? 'Codes' : GROUP_LABEL[k])
      const navBtn = (ic: string, text: string, on: boolean, fn: () => void, count?: number) =>
        h('button', { class: 'nav' + (on ? ' on' : ''), type: 'button', 'aria-current': on ? 'page' : false, onclick: fn },
          icon(ic, 17), h('span', { class: 'nl' }, text), ...(count != null ? [h('span', { class: 'cnt' }, String(count))] : []))
      const inItems = panel.k === 'item' || panel.k === 'edit'
      side.replaceChildren(
        lockup(),
        h('div', { class: 'sec' }, 'Vaults'),
        ...vaults.map((v) => navBtn('vault', v.name || 'Vault', v.id === vault.id, async () => {
          vault = v; sel = undefined; kind = 'all'; q = ''; search.value = ''; panel = { k: 'item' }; await load(); drawAll()
        })),
        h('div', { class: 'sec' }, 'Categories'),
        ...kinds.map((k) => navBtn(k === 'all' ? 'all' : k === 'codes' ? 'clock' : k, label(k), inItems && kind === k,
          () => { kind = k; panel = { k: 'item' }; drawList(); drawDetail(); drawSide() },
          rows.filter((r) => k === 'all' || (k === 'codes' ? !!r.item.totp : r.item.type === k)).length)),
        h('div', { class: 'sec' }, 'Tools'),
        navBtn('gen', 'Generator', panel.k === 'generator', () => go({ k: 'generator' })),
        navBtn('import', 'Import', panel.k === 'import', () => go({ k: 'import' })),
        navBtn('gear', 'Settings', panel.k === 'settings', () => go({ k: 'settings' })),
        h('div', { class: 'grow' }),
        h('button', { class: 'nav', type: 'button', onclick: async () => { await pass.lock(); await render() } }, icon('lock', 17), h('span', { class: 'nl' }, 'Lock')),
        h('p', { class: 'note' }, 'Encrypted on this device.'),
      )
    }

    function drawList() {
      const shown = filterItems(rows, kind === 'codes' ? 'all' : kind, q).filter((r) => kind !== 'codes' || r.item.totp)
      const row = (r: ItemRow) => h('button', { class: 'row' + (r.id === sel ? ' sel' : ''), type: 'button', onclick: () => select(r.id) },
        tile(r.item), h('span', { class: 'txt' }, h('span', { class: 't' }, r.item.title), h('span', { class: 's' }, subtitle(r.item))))
      const body = loadErr ? [h('div', { class: 'error' }, loadErr)]
        : !shown.length ? [h('div', { class: 'empty' }, rows.length ? 'No result' : 'This vault is empty')]
        : groupByLetter(shown).flatMap(([l, rs]) => [h('div', { class: 'letter' }, l), h('div', { class: 'group' }, ...rs.map(row))])
      listCol.replaceChildren(
        h('div', { class: 'listbar' }, h('h2', {}, vault.name || 'Vault'),
          h('button', { class: 'edit', type: 'button', onclick: () => go({ k: 'edit', type: 'login' }) }, icon('plus', 14), 'New item')),
        h('div', { class: 'search' }, icon('search', 18), search), h('div', { class: 'list' }, ...body))
    }

    function drawDetail() {
      const r = current()
      if (panel.k === 'generator') return detail.replaceChildren(generatorPanel())
      if (panel.k === 'import') return detail.replaceChildren(importPanel())
      if (panel.k === 'settings') return detail.replaceChildren(settingsPanel())
      if (panel.k === 'edit') return detail.replaceChildren(editPanel(panel.row, panel.type))
      if (!r) return detail.replaceChildren(h('div', { class: 'empty big' }, icon('vault', 40), h('p', {}, 'Select an item, or add a new one.')))
      detail.replaceChildren(itemPanel(r))
    }
    const drawAll = () => { drawSide(); drawList(); drawDetail() }

    // ---- item detail ----
    function itemPanel(r: ItemRow): HTMLElement {
      const it = r.item
      const copy = async (v: string) => { await navigator.clipboard.writeText(v); void pass.touch(); toast('Copied') }
      const field = (id: string, name: string, value: string, hidden: boolean) => {
        const masked = hidden && !revealed.has(id)
        return h('div', { class: 'field' }, h('div', { class: 'k' }, name), h('div', { class: 'box' },
          h('div', { class: 'v' }, masked ? '••••••••••••' : value),
          h('div', { class: 'actions' },
            ...(hidden ? [iconBtn(masked ? 'eye' : 'eye-off', masked ? 'Reveal' : 'Hide', () => { revealed.has(id) ? revealed.delete(id) : revealed.add(id); drawDetail() })] : []),
            iconBtn('copy', `Copy ${name}`, () => void copy(value)))))
      }
      const code = h('div', { class: 'field' }, h('div', { class: 'k' }, 'One-time code'), h('div', { class: 'box' }, totpLive(it.totp ?? '')))
      return h('article', { class: 'item' },
        h('div', { class: 'head' }, tile(it, true), h('div', { class: 'grow' }, h('h1', {}, it.title), h('span', { class: 'tag' }, TYPE_LABEL[it.type] ?? it.type)),
          h('button', { class: 'edit', type: 'button', onclick: () => go({ k: 'edit', row: r, type: it.type }) }, icon('edit', 14), 'Edit')),
        ...it.fields.map((f) => field(f.id, f.name, f.value, f.kind === 'hidden')),
        ...(it.totp ? [code] : []),
        ...it.urls.map((u, i) => field(`url${i}`, 'Website', u, false)),
        ...(it.notes ? [field('notes', 'Notes', it.notes, false)] : []),
        pickBlock(pass, vault.id, r, toast),
        h('p', { class: 'sub' }, `Changed ${new Date(it.updated).toLocaleString()}`))
    }
    function totpLive(secret: string): HTMLElement {
      const box = h('span', { class: 'live' })
      const tick = async () => {
        if (!box.isConnected && box.dataset.seen) return clearInterval(timer)
        box.dataset.seen = '1'
        try {
          const st = await pass.totp(secret)
          box.replaceChildren(h('span', { class: 'v big' }, groupCode(st.code)), h('span', { class: 'ring-n' + (st.remaining <= 5 ? ' low' : '') }, `${st.remaining}s`),
            iconBtn('copy', 'Copy code', () => { void navigator.clipboard.writeText(st.code); void pass.touch(); toast('Copied') }))
        } catch { box.replaceChildren(h('span', { class: 'bad' }, 'Invalid secret')); clearInterval(timer) }
      }
      const timer = setInterval(() => void tick(), 1000)
      void tick()
      return box
    }

    // ---- editor (draft rules live in edit.ts: shared with the popup) ----
    function editPanel(row: ItemRow | undefined, type: ItemType): HTMLElement {
      const draft: Item = row ? structuredClone(row.item) : blankItem(type)
      const shownPw = new Set<string>()
      let confirmDelete = false
      const wrap = h('div', { class: 'editor' })
      const err = h('div', { class: 'error', hidden: true })
      const showErr = (msg: string) => {
        err.replaceChildren(msg, ...(msg === CONFLICT_MSG ? [h('button', { class: 'link', type: 'button', onclick: async () => { await load(); sel = row?.id; panel = { k: 'item' }; drawAll() } }, 'Reload')] : []))
        err.removeAttribute('hidden')
      }
      const input = (value: string, on: (v: string) => void, attrs: Record<string, any> = {}) => {
        const i = h('input', { type: 'text', value, autocomplete: 'off', spellcheck: 'false', ...attrs })
        i.addEventListener('input', () => on(i.value))
        return i
      }
      const draw = () => {
        const fields = draft.fields.map((f, n) => h('div', { class: 'ed-field' },
          h('div', { class: 'ed-line' }, input(f.name, (v) => { f.name = v }, { placeholder: 'Name', 'aria-label': 'Field name' }),
            iconBtn('trash', 'Remove field', () => { draft.fields.splice(n, 1); draw() })),
          h('div', { class: 'ed-line' },
            input(f.value, (v) => { f.value = v }, { placeholder: 'Value', 'aria-label': `${f.name || 'Field'} value`, type: f.kind === 'hidden' && !shownPw.has(f.id) ? 'password' : 'text' }),
            ...(f.kind === 'hidden' ? [iconBtn(shownPw.has(f.id) ? 'eye-off' : 'eye', shownPw.has(f.id) ? 'Hide' : 'Reveal', () => { shownPw.has(f.id) ? shownPw.delete(f.id) : shownPw.add(f.id); draw() })] : []),
            ...(f.kind === 'hidden' && /pass/i.test(f.name) ? [iconBtn('gen', 'Generate password', async () => { try { f.value = await pass.generate(DEFAULT_GEN); shownPw.add(f.id); draw() } catch (e) { showErr(fail(e)) } })] : []),
            h('label', { class: 'ed-hide' }, (() => { const c = h('input', { type: 'checkbox' }); c.checked = f.kind === 'hidden'; c.addEventListener('change', () => { f.kind = c.checked ? 'hidden' : 'text'; draw() }); return c })(), 'Hidden'))))
        const urls = draft.urls.map((u, n) => h('div', { class: 'ed-line' },
          input(u, (v) => { draft.urls[n] = v }, { placeholder: 'https://example.com', 'aria-label': 'Website' }),
          iconBtn('trash', 'Remove website', () => { draft.urls.splice(n, 1); draw() })))
        const notes = h('textarea', { rows: '4', 'aria-label': 'Notes' })
        notes.value = draft.notes
        notes.addEventListener('input', () => { draft.notes = notes.value })
        const save = h('button', { class: 'primary', type: 'submit' }, row ? 'Save' : 'Add')
        const typeRow = row ? [] : [h('div', { class: 'chips' }, ...(['login', 'card', 'identity', 'note'] as ItemType[]).map((t) =>
          h('button', { class: 'chip' + (draft.type === t ? ' on' : ''), type: 'button', onclick: () => { const d = blankItem(t); d.title = draft.title; Object.assign(draft, d); draw() } }, TYPE_LABEL[t])))]
        const form = h('form', { class: 'ed' }, ...typeRow,
          h('label', {}, 'Title', input(draft.title, (v) => { draft.title = v }, { autofocus: true })),
          h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Fields'), ...fields,
            h('button', { class: 'chip', type: 'button', onclick: () => { draft.fields.push({ id: crypto.randomUUID(), name: '', kind: 'text', value: '' }); draw() } }, '+ Add field')),
          h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Websites'), ...urls,
            h('button', { class: 'chip', type: 'button', onclick: () => { draft.urls.push(''); draw() } }, '+ Add website')),
          ...(draft.type === 'login' ? [h('label', {}, 'One-time code secret', input(draft.totp ?? '', (v) => { draft.totp = v }, { placeholder: 'Base32 secret or otpauth:// link', type: 'password' }))] : []),
          h('label', {}, 'Notes', notes), err,
          h('div', { class: 'ed-actions' }, save, h('button', { class: 'link', type: 'button', onclick: () => go({ k: 'item' }) }, 'Cancel'),
            ...(row ? [confirmDelete
              ? h('span', { class: 'ed-del' }, 'Delete this item for good?', h('button', { class: 'danger', type: 'button', onclick: del }, 'Delete'),
                  h('button', { class: 'link', type: 'button', onclick: () => { confirmDelete = false; draw() } }, 'Keep'))
              : h('button', { class: 'danger-link', type: 'button', onclick: () => { confirmDelete = true; draw() } }, icon('trash', 14), 'Delete item')] : [])))
        form.addEventListener('submit', async (ev) => {
          ev.preventDefault()
          save.setAttribute('disabled', '')
          try {
            if (row) await pass.saveItem(vault.id, row.id, draft, row.revision)
            else sel = await pass.createItem(vault.id, draft)
            await load(); panel = { k: 'item' }; drawAll()
          } catch (e) { showErr((e as Error).message); save.removeAttribute('disabled') }
        })
        wrap.replaceChildren(h('h1', {}, row ? 'Edit item' : 'New item'), form)
      }
      const del = async () => {
        try { await pass.deleteItem(vault.id, row!.id, row!.revision); sel = undefined; await load(); panel = { k: 'item' }; drawAll() }
        catch (e) { confirmDelete = false; draw(); showErr((e as Error).message) }
      }
      draw()
      return wrap
    }

    // ---- generator ----
    function generatorPanel(): HTMLElement {
      const o: GenOptions = { ...DEFAULT_GEN }
      const out = h('div', { class: 'v big gen-out', 'aria-live': 'polite' })
      const meter = h('p', { class: 'sub' })
      const err = h('div', { class: 'error', hidden: true })
      let value = ''
      const make = async () => {
        err.setAttribute('hidden', '')
        try {
          value = await pass.generate(o)
          out.textContent = value
          meter.textContent = strengthLabel(await pass.entropy(o))
        } catch (e) { err.textContent = fail(e); err.removeAttribute('hidden') }
      }
      const len = h('input', { type: 'range', min: '8', max: '40', value: String(o.length), 'aria-label': 'Length' })
      const lenLabel = h('span', {}, String(o.length))
      len.addEventListener('input', () => { o.length = Number(len.value); lenLabel.textContent = len.value; if (genLengthOk(o.length)) void make() })
      const box = (key: 'lower' | 'upper' | 'digits' | 'symbols', text: string) => {
        const c = h('input', { type: 'checkbox' }); c.checked = o[key]
        c.addEventListener('change', () => { o[key] = c.checked; if (!(o.lower || o.upper || o.digits || o.symbols)) { o[key] = true; c.checked = true } void make() })
        return h('label', { class: 'ed-hide' }, c, text)
      }
      void make()
      return h('div', { class: 'panel' }, h('h1', {}, 'Password generator'), h('p', { class: 'sub' }, 'Made on this device. Nothing is sent anywhere.'),
        h('div', { class: 'box gen' }, out, h('div', { class: 'actions' }, iconBtn('gen', 'New password', () => void make()), iconBtn('copy', 'Copy', () => { if (value) { void navigator.clipboard.writeText(value); void pass.touch(); toast('Copied') } }))),
        meter, err,
        h('label', { class: 'range' }, h('span', {}, 'Length ', lenLabel), len),
        h('div', { class: 'opts' }, box('lower', 'a-z'), box('upper', 'A-Z'), box('digits', '0-9'), box('symbols', '!@#')))
    }

    // ---- import ----
    function importPanel(): HTMLElement {
      let format: ImportFormat = '1pux'
      let file: File | undefined
      let bytes: Uint8Array | undefined
      let preview: ImportPreview | undefined
      let busy = false
      let msg = ''
      let isErr = false
      const wrap = h('div', { class: 'panel' })
      const draw = () => {
        const fmt = h('select', { 'aria-label': 'Format', onchange: (e: Event) => { format = (e.target as HTMLSelectElement).value as ImportFormat; preview = undefined; msg = ''; if (bytes) void check(); else draw() } },
          ...IMPORT_FORMATS.map((f) => h('option', { value: f.id, selected: f.id === format }, f.label)))
        const pick = h('input', { type: 'file', accept: IMPORT_FORMATS.find((f) => f.id === format)!.accept, 'aria-label': 'Export file' })
        pick.addEventListener('change', async () => {
          file = pick.files?.[0]; preview = undefined; msg = ''
          bytes = file ? new Uint8Array(await file.arrayBuffer()) : undefined
          if (bytes) await check(); else draw()
        })
        const rowsOut = preview ? [
          h('div', { class: 'group imp' }, ...(['login', 'card', 'identity', 'note'] as ItemType[]).map((t) =>
            h('div', { class: 'imp-row' }, h('span', {}, GROUP_LABEL[t]), h('b', {}, String(preview!.counts[t] ?? 0)))),
            h('div', { class: 'imp-row' }, h('span', {}, 'Skipped'), h('b', {}, String(preview.skipped.length)))),
          ...(preview.skipped.length ? [h('details', { class: 'skips' }, h('summary', {}, 'Why were items skipped?'),
            h('ul', {}, ...preview.skipped.slice(0, 50).map((s) => h('li', {}, `${s.label || '(no title)'}: ${s.reason}`))))] : []),
          h('button', { class: 'primary', type: 'button', disabled: busy || preview.total === 0, onclick: () => void commit() }, importLine(preview, vault.name || 'this vault')),
        ] : []
        wrap.replaceChildren(h('h1', {}, 'Import'),
          h('p', { class: 'sub' }, 'Your file is read on this device and encrypted before it is stored. It is never uploaded as it is.'),
          h('label', {}, 'Format', fmt), h('label', {}, 'Export file', pick),
          ...(msg ? [h('div', { class: isErr ? 'error' : 'okmsg' }, msg)] : []), ...rowsOut)
      }
      const check = async () => {
        try { preview = await pass.importPreview(format, bytes!); msg = '' } catch (e) { preview = undefined; msg = fail(e); isErr = true }
        draw()
      }
      const commit = async () => {
        busy = true; msg = 'Importing...'; isErr = false; draw()
        try {
          const r = await pass.importCommit(vault.id, format, bytes!)
          msg = `Imported ${r.imported} item${r.imported === 1 ? '' : 's'}${r.failed.length ? `, ${r.failed.length} failed (${r.failed[0]!.reason})` : ''}.`
          isErr = r.failed.length > 0
          preview = undefined; bytes = undefined; file = undefined
          await load(); drawList(); drawSide()
        } catch (e) { msg = fail(e); isErr = true }
        busy = false; draw()
      }
      draw()
      return wrap
    }

    // ---- settings ----
    function settingsPanel(): HTMLElement {
      const wrap = h('div', { class: 'panel' })
      const draw = async () => {
        let min = 15, never: string[] = []
        try { [min, never] = await Promise.all([pass.autoLockMinutes(), pass.neverOfferList()]) } catch { /* shown empty */ }
        const sel = h('select', { 'aria-label': 'Auto-lock after' }, ...AUTOLOCK_CHOICES.map((m) =>
          h('option', { value: String(m), selected: m === min }, m < 60 ? `${m} minutes` : m === 60 ? '1 hour' : `${m / 60} hours`)))
        sel.addEventListener('change', async () => { await pass.setAutoLockMinutes(Number(sel.value)); toast('Saved') })
        const add = h('input', { type: 'text', placeholder: 'example.com', 'aria-label': 'Site', autocomplete: 'off' })
        const addForm = h('form', { class: 'ed-line' }, add, h('button', { type: 'submit' }, 'Add site'))
        addForm.addEventListener('submit', async (ev) => { ev.preventDefault(); if (add.value.trim()) { await pass.setNeverOffer(add.value, true); void draw() } })
        wrap.replaceChildren(h('h1', {}, 'Settings'),
          h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Auto-lock'), sel,
            h('p', { class: 'sub' }, 'Pass locks itself after this long without use. Unlocking needs your password again.')),
          h('div', { class: 'ed-sec' }, h('div', { class: 'k' }, 'Never offer on these sites'),
            h('p', { class: 'sub' }, 'No fill menu and no save prompt on them.'),
            ...(never.length ? [h('div', { class: 'group' }, ...never.map((s) => h('div', { class: 'row static' }, h('span', { class: 'txt' }, h('span', { class: 't' }, s)),
              iconBtn('trash', `Offer on ${s} again`, async () => { await pass.setNeverOffer(s, false); void draw() }))))] : [h('div', { class: 'empty' }, 'No sites')]),
            addForm))
      }
      void draw()
      return wrap
    }

    drawAll()
  }

  async function render() {
    stopWatch?.()
    const s = await pass.state()
    if (s === 'signed-out') authScreen('sign-in', await pass.email())
    else if (s === 'locked') authScreen((await pass.needsPhrase()) ? 'phrase' : 'unlock', await pass.email())
    else await vaultApp()
  }
  render().catch((e) => show(h('div', { class: 'auth' }, lockup(), h('div', { class: 'error' }, String(e)))))
  return { render }
}
