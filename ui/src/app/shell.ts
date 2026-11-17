// The signed-in app: sidebar, list column and detail column, the lock watch and the shared Ctx.
import { chipKinds, filterItems, groupByLetter, GROUP_LABEL, subtitle } from '../list.ts'
import type { ItemRow, ItemType, PassApi, Vault } from '../pass.ts'
import { errMessage } from '../pass.ts'
import { clearClipboardNow } from './clipboard.ts'
import type { AppOptions, Ctx, Panel } from './ctx.ts'
import { editPanel } from './editor.ts'
import { generatorPanel } from './generator.ts'
import { h, icon, lockup, navBtn, tile } from './dom.ts'
import { importPanel } from './import.ts'
import { itemPanel, revealed } from './item.ts'
import { settingsPanel } from './settings.ts'
import { noVaults, vaultNav } from './vaults.ts'

type Kind = ItemType | 'all' | 'codes'

/** Draws the signed-in app into `root`. Resolves to a stop function (clears the lock watch and listeners). */
export async function vaultApp(root: HTMLElement, pass: PassApi, opts: AppOptions, render: () => Promise<void>): Promise<() => void> {
  const fail = (e: unknown) => errMessage((e as Error).message) || (e as Error).message
  const show = (...n: Node[]) => root.replaceChildren(...n)
  let vaults: Vault[]
  try { vaults = await pass.vaults() } catch (e) {
    show(h('div', { class: 'auth' }, lockup(), h('div', { class: 'error' }, fail(e)), h('button', { onclick: () => void render() }, 'Try again')))
    return () => {}
  }
  const ctx: Ctx = {
    pass, opts, vaults, vault: vaults[0]!, rows: [], sel: undefined,
    load, reloadVaults, setVault, drawAll, go, select, fail, render,
  }
  if (!vaults.length) { show(noVaults(ctx)); return () => {} }

  let stop: (() => void) | undefined
  let kind: Kind = 'all'
  let q = ''
  let panel: Panel = { k: 'item' }
  let loadErr = ''
  // While locked (auto-lock, popup Lock, sign-out) drop every decrypted row and show the locked view; touch() only
  // while unlocked, so a page that shows nothing never keeps the session alive.
  const idle = () => void pass.touch()
  const watch = async () => {
    let s: string
    try { s = await pass.state() } catch { return }
    if (s === 'unlocked') return
    stop?.(); ctx.rows = []; ctx.sel = undefined; revealed.clear(); q = ''
    void clearClipboardNow()
    await render()
  }

  async function load() {
    try { ctx.rows = await pass.items(ctx.vault.id); loadErr = '' } catch (e) {
      if (/locked/i.test((e as Error).message)) return void render()
      loadErr = fail(e)
    }
    if (ctx.sel && !ctx.rows.some((r) => r.id === ctx.sel)) ctx.sel = undefined
  }
  async function reloadVaults() {
    ctx.vaults = await pass.vaults()
    ctx.vault = ctx.vaults.find((v) => v.id === ctx.vault.id) ?? ctx.vaults[0] ?? ctx.vault
  }
  async function setVault(v: Vault) {
    ctx.vault = v; ctx.sel = undefined; kind = 'all'; q = ''; search.value = ''; panel = { k: 'item' }
    await load(); drawAll()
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
  stop = () => { clearInterval(poll); root.removeEventListener('pointerdown', idle); root.removeEventListener('keydown', idle); stop = undefined }
  const stopNow = () => stop?.()

  function go(p: Panel) { panel = p; drawDetail(); drawSide() }
  function select(id: string) { ctx.sel = id; revealed.clear(); panel = { k: 'item' }; drawList(); drawDetail(); drawSide() }
  const current = () => ctx.rows.find((r) => r.id === ctx.sel)

  function drawSide() {
    const rows = ctx.rows
    const kinds = chipKinds(rows) as Kind[]
    if (rows.some((r) => r.item.totp)) kinds.push('codes')
    const label = (k: Kind) => (k === 'all' ? 'All items' : k === 'codes' ? 'Codes' : GROUP_LABEL[k])
    const inItems = panel.k === 'item' || panel.k === 'edit'
    side.replaceChildren(
      lockup(),
      ...vaultNav(ctx),
      h('div', { class: 'sec' }, 'Categories'),
      ...kinds.map((k) => navBtn(k === 'all' ? 'all' : k === 'codes' ? 'clock' : k, label(k), inItems && kind === k,
        () => { kind = k; panel = { k: 'item' }; drawList(); drawDetail(); drawSide() },
        rows.filter((r) => k === 'all' || (k === 'codes' ? !!r.item.totp : r.item.type === k)).length)),
      h('div', { class: 'sec' }, 'Tools'),
      navBtn('gen', 'Generator', panel.k === 'generator', () => go({ k: 'generator' })),
      navBtn('import', 'Import', panel.k === 'import', () => go({ k: 'import' })),
      navBtn('gear', 'Settings', panel.k === 'settings', () => go({ k: 'settings' })),
      h('div', { class: 'grow' }),
      h('button', { class: 'nav', type: 'button', onclick: async () => { void clearClipboardNow(); await pass.lock(); await render() } }, icon('lock', 17), h('span', { class: 'nl' }, 'Lock')),
      h('p', { class: 'note' }, 'Encrypted on this device.'),
    )
  }

  function drawList() {
    const rows = ctx.rows
    const shown = filterItems(rows, kind === 'codes' ? 'all' : kind, q).filter((r) => kind !== 'codes' || r.item.totp)
    const row = (r: ItemRow) => h('button', { class: 'row' + (r.id === ctx.sel ? ' sel' : ''), type: 'button', onclick: () => select(r.id) },
      tile(r.item), h('span', { class: 'txt' }, h('span', { class: 't' }, r.item.title), h('span', { class: 's' }, subtitle(r.item))))
    const body = loadErr ? [h('div', { class: 'error' }, loadErr)]
      : !shown.length ? [h('div', { class: 'empty' }, rows.length ? 'No result' : 'This vault is empty')]
      : groupByLetter(shown).flatMap(([l, rs]) => [h('div', { class: 'letter' }, l), h('div', { class: 'group' }, ...rs.map(row))])
    listCol.replaceChildren(
      h('div', { class: 'listbar' }, h('h2', {}, ctx.vault.name || 'Vault'),
        h('button', { class: 'edit', type: 'button', onclick: () => go({ k: 'edit', type: 'login' }) }, icon('plus', 14), 'New item')),
      h('div', { class: 'search' }, icon('search', 18), search), h('div', { class: 'list' }, ...body))
  }

  function drawDetail() {
    const r = current()
    if (panel.k === 'generator') return detail.replaceChildren(generatorPanel(ctx))
    if (panel.k === 'import') return detail.replaceChildren(importPanel(ctx))
    if (panel.k === 'settings') return detail.replaceChildren(settingsPanel(ctx))
    if (panel.k === 'edit') return detail.replaceChildren(editPanel(ctx, panel.row, panel.type, panel.draft))
    if (!r) return detail.replaceChildren(h('div', { class: 'empty big' }, icon('vault', 40), h('p', {}, 'Select an item, or add a new one.')))
    detail.replaceChildren(itemPanel(ctx, r))
  }
  function drawAll() { drawSide(); drawList(); drawDetail() }

  drawAll()
  return stopNow
}
