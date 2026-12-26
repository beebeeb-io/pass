// Command palette (PM-03i): fuzzy search over the items already on the device plus commands. No network, no innerHTML.
import type { Ctx, Panel } from './ctx.ts'
import { isKeyEntry } from '../pass.ts'
import type { Item, ItemRow, ItemType } from '../pass.ts'
import { keyTile, openKeyEntry } from './key-entry.ts'
import { copyText } from './clipboard.ts'
import { h, icon, tile, toast } from './dom.ts'
import { subtitle, typeWord } from '../list.ts'
import { emptyState } from './ui.ts'
import { t } from '../i18n.ts'
import { writable } from './plan.ts'

/** Subsequence match score, higher is better; -1 = no match. Prefix and word-start hits rank first. */
export function fuzzy(q: string, text: string): number {
  const needle = q.trim().toLowerCase()
  if (!needle) return 0
  const hay = text.toLowerCase()
  const at = hay.indexOf(needle)
  if (at >= 0) return 1000 - at - (at === 0 || /\W/.test(hay[at - 1]!) ? 0 : 20) - hay.length / 100
  let i = 0, score = 0, last = -2
  for (let j = 0; j < hay.length && i < needle.length; j++) {
    if (hay[j] === needle[i]) { score += j === last + 1 ? 8 : 2; last = j; i++ }
  }
  return i === needle.length ? score : -1
}

const NEW_TYPES: ItemType[] = ['login', 'note', 'card', 'identity', 'password', 'ssh', 'wifi', 'api_credential']
const TYPE_ICON: Record<string, string> = { login: 'login', note: 'note', card: 'card', identity: 'identity', password: 'key' }

interface Entry { key: string; title: string; sub: string; ic: string; row?: ItemRow; run(): void | Promise<void>; score: number }

const fieldOf = (it: Item, names: string[], kinds: string[] = []) =>
  it.fields.find((f) => f.value && names.includes(f.name.toLowerCase())) ?? it.fields.find((f) => f.value && kinds.includes(f.kind))

export function openCmdk(ctx: Ctx): void {
  if (document.querySelector('.cmdk-scrim')) return
  const prev = document.activeElement as HTMLElement | null
  const mac = /Mac|iPhone|iPad/.test(navigator.platform)
  const go = (p: Panel) => ctx.go(p)

  const commands = (): Entry[] => {
    const mk = (key: string, title: string, ic: string, run: () => void | Promise<void>): Entry => ({ key, title, sub: '', ic, run, score: 0 })
    return [
      ...(writable(ctx) ? NEW_TYPES : []).map((ty) => mk('new:' + ty, t('cmdk.new', { type: typeWord(ty) }), 'plus', () => go({ k: 'edit', type: ty }))),
      mk('lock', t('cmdk.lock'), 'lock', async () => { await ctx.pass.lock(); await ctx.render() }),
      mk('generator', t('cmdk.generator'), 'gen', () => go({ k: 'generator' })),
      mk('settings', t('cmdk.settings'), 'gear', () => go({ k: 'settings' })),
      ...ctx.vaults.filter((v) => v.id !== ctx.vault.id).map((v) => mk('vault:' + v.id, t('cmdk.vault', { name: v.name }), 'vault', () => ctx.setVault(v))),
      mk('tool:health', t('cmdk.tool.health'), 'key', () => go({ k: 'health' })),
      ...(writable(ctx) ? [mk('tool:import', t('cmdk.tool.import'), 'import', () => go({ k: 'import' }))] : []),
      mk('tool:export', t('cmdk.tool.export'), 'import', () => go({ k: 'export' })),
      mk('tool:send', t('cmdk.tool.send'), 'copy', () => go({ k: 'send' })),
      mk('tool:share', t('cmdk.tool.share'), 'identity', () => go({ k: 'shared' })),
      mk('tool:account', t('cmdk.tool.history'), 'identity', () => go({ k: 'account', tab: 'account' })),
    ]
  }

  const itemEntries = (): Entry[] => ctx.rows.filter((r) => !r.item.trashed).map((r) => ({
    key: 'item:' + r.id, title: r.item.title || t('cmdk.untitled'), sub: subtitle(r.item), ic: TYPE_ICON[r.item.type] ?? 'login', row: r,
    run: () => { ctx.setFilter?.({}); ctx.select(r.id) }, score: 0,
  }))

  let all: Entry[] = []
  let shown: Entry[] = []
  let sel = 0
  const input = h('input', { type: 'text', role: 'combobox', 'aria-expanded': 'true', 'aria-controls': 'cmdk-list', 'aria-autocomplete': 'list',
    placeholder: t('cmdk.placeholder'), 'aria-label': t('cmdk.placeholder'), autocomplete: 'off', spellcheck: 'false' }) as HTMLInputElement
  const list = h('div', { class: 'cmdk-list', id: 'cmdk-list', role: 'listbox', 'aria-label': t('cmdk.label') })
  const count = h('div', { class: 'cmdk-count', 'aria-live': 'polite' })
  const box = h('div', { class: 'cmdk', role: 'dialog', 'aria-modal': 'true', 'aria-label': t('cmdk.label') },
    h('div', { class: 'dlg-head' }, h('span', { class: 'dlg-title' }, t('cmdk.title')),
      h('button', { class: 'dlg-x ghost', type: 'button', 'aria-label': 'Close', onclick: () => close() }, icon('x', 14))),
    h('div', { class: 'cmdk-in' }, h('div', { class: 'inp' }, icon('search', 16), input)), count, list,
    h('div', { class: 'cmdk-foot' }, t('cmdk.foot', { mod: mac ? '⌘' : 'Ctrl ' })))
  const scrim = h('div', { class: 'cmdk-scrim' }, box)

  function close() {
    scrim.remove()
    if (prev && prev.isConnected) prev.focus()
  }

  function refilter() {
    const q = input.value
    const scored = all.map((e) => ({ ...e, score: fuzzy(q, e.title + ' ' + e.sub) })).filter((e) => e.score >= 0)
    const items = scored.filter((e) => e.row).sort((a, b) => b.score - a.score).slice(0, 30)
    const cmds = scored.filter((e) => !e.row).sort((a, b) => b.score - a.score).slice(0, q.trim() ? 8 : 6)
    shown = [...items, ...cmds]
    sel = Math.min(sel, Math.max(0, shown.length - 1))
    draw(items.length)
  }

  function draw(nItems: number) {
    const kids: Node[] = []
    shown.forEach((e, i) => {
      if (i === 0 && nItems > 0) kids.push(h('div', { class: 'cmdk-sec', role: 'presentation' }, t('cmdk.items')))
      if (i === nItems) kids.push(h('div', { class: 'cmdk-sec', role: 'presentation' }, t('cmdk.commands')))
      kids.push(h('div', { class: 'cmdk-row', role: 'option', id: 'cmdk-o' + i, 'aria-selected': String(i === sel),
        onclick: () => void run(e), onmousemove: () => { if (sel !== i) { sel = i; mark() } } },
        e.row ? (isKeyEntry(e.row.item) ? keyTile(undefined, 'tile') : tile(e.row.item)) : h('span', { class: 'tile' }, icon(e.ic, 16)),
        h('span', { class: 'cmdk-txt' }, h('span', { class: 't' }, e.title),
          ...(e.sub ? [h('span', { class: e.row && e.row.item.type !== 'login' && !isKeyEntry(e.row.item) ? 's mono' : 's' }, e.sub)] : [])),
        h('span', { class: 'kbd cmdk-enter', 'aria-hidden': 'true' }, '↵')))
    })
    if (!shown.length) kids.push(h('div', { class: 'cmdk-empty', role: 'presentation' },
      emptyState({ icon: 'search', title: t('cmdk.emptyTitle', { q: input.value.trim() }), body: t('cmdk.emptyBody') })))
    count.textContent = shown.length ? t(shown.length === 1 ? 'cmdk.result1' : 'cmdk.resultsN', { n: shown.length }) : ''
    count.hidden = !shown.length
    list.replaceChildren(...kids)
    mark()
  }

  function mark() {
    list.querySelectorAll('[role="option"]').forEach((el, i) => el.setAttribute('aria-selected', String(i === sel)))
    const cur = list.querySelector(`#cmdk-o${sel}`)
    if (cur) { input.setAttribute('aria-activedescendant', `cmdk-o${sel}`); (cur as HTMLElement).scrollIntoView?.({ block: 'nearest' }) } else input.removeAttribute('aria-activedescendant')
  }

  async function run(e: Entry) {
    close()
    try { await e.run() } catch (err) { toast(ctx.fail(err)) }
  }

  async function copy(what: 'password' | 'username') {
    const e = shown[sel]
    if (!e?.row) return
    // Its password is not here: open it with the confirm card, copy nothing.
    if (what === 'password' && isKeyEntry(e.row.item)) { const id = e.row.id; close(); ctx.setFilter?.({}); return openKeyEntry(ctx, id) }
    const f = what === 'password' ? fieldOf(e.row.item, ['password'], ['hidden']) : fieldOf(e.row.item, ['username', 'user', 'email'], ['email'])
    if (!f) { toast(t('cmdk.noField', { what: t('cmdk.' + what) })); return }
    close()
    try { await copyText(ctx.pass, f.value, t('cmdk.' + what)) } catch (err) { toast(ctx.fail(err)) }
  }

  scrim.addEventListener('keydown', (ev) => {
    const mod = ev.ctrlKey || ev.metaKey
    if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); close() }
    else if (ev.key === 'ArrowDown' || (ev.ctrlKey && ev.key === 'n')) { ev.preventDefault(); if (shown.length) { sel = (sel + 1) % shown.length; mark() } }
    else if (ev.key === 'ArrowUp' || (ev.ctrlKey && ev.key === 'p')) { ev.preventDefault(); if (shown.length) { sel = (sel - 1 + shown.length) % shown.length; mark() } }
    else if (ev.key === 'Enter') { ev.preventDefault(); const e = shown[sel]; if (e) void run(e) }
    else if (mod && ev.key.toLowerCase() === 'c' && input.selectionStart === input.selectionEnd) { ev.preventDefault(); void copy(ev.shiftKey ? 'username' : 'password') }
    else if (mod && ev.key.toLowerCase() === 'k') { ev.preventDefault(); ev.stopPropagation(); close() }
    else if (ev.key === 'Tab') { ev.preventDefault(); input.focus() } // the input is the only tab stop: focus stays trapped
  })
  scrim.addEventListener('mousedown', (ev) => { if (ev.target === scrim) close() })
  input.addEventListener('input', () => { sel = 0; refilter() })

  all = [...itemEntries(), ...commands()]
  document.body.append(scrim)
  refilter()
  input.focus()
}
