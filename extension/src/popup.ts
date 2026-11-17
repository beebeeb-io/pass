import { errMessage, filterItems, groupByLetter, subtitle } from './pass.ts'
import { remotePass } from './remote.ts'
import type { Item, ItemRow, ItemType, Vault } from './pass.ts'

const pass = remotePass()
const app = document.getElementById('app')!

function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Record<string, any> = {}, ...kids: (Node | string)[]) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (k === 'class') e.className = v
    else e.setAttribute(k, v)
  }
  e.append(...kids)
  return e
}
const lockup = () => h('div', { class: 'lockup' }, h('span', { class: 'dot' }), 'Beebeeb', h('span', { class: 'product' }, 'Pass'))
const tile = (title: string, big = false) => h('span', { class: 'tile' + (big ? ' lg' : '') }, (title.trim()[0] ?? '?').toUpperCase())
const show = (...n: Node[]) => app.replaceChildren(h('div', { class: 'screen' }, ...n))
function toast(msg: string) {
  const t = h('div', { class: 'toast' }, msg)
  document.body.append(t)
  setTimeout(() => t.remove(), 1500)
}

function authForm(kind: 'sign-in' | 'unlock', email: string) {
  const err = h('div', { class: 'error', hidden: '' })
  const em = h('input', { type: 'email', autocomplete: 'username', value: email, ...(kind === 'unlock' ? { readonly: '' } : {}) })
  const pw = h('input', { type: 'password', autocomplete: 'current-password', autofocus: '' })
  const go = h('button', { class: 'primary', type: 'submit' }, kind === 'sign-in' ? 'Sign in' : 'Unlock')
  const form = h('form', { class: 'screen', style: 'padding:0;min-height:0' },
    h('label', {}, 'Email', em), h('label', {}, 'Password', pw), err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      const out = await (kind === 'sign-in' ? pass.signIn(em.value.trim(), pw.value) : pass.unlock(pw.value))
      if (out === 'second_factor') return secondFactorScreen()
      await render()
    } catch (e) {
      err.textContent = errMessage((e as Error).message) || (e as Error).message
      err.removeAttribute('hidden')
      go.removeAttribute('disabled')
    }
  })
  return form
}

async function signInScreen() {
  show(lockup(), h('h1', {}, 'Sign in'), h('p', { class: 'sub' }, 'Use your Beebeeb account. Same password, same recovery phrase.'),
    authForm('sign-in', await pass.email()))
}
async function unlockScreen() {
  if (await pass.needsPhrase()) return phraseScreen()
  show(lockup(), h('h1', {}, 'Locked'), h('p', { class: 'sub' }, 'Enter your password to unlock Pass.'),
    authForm('unlock', await pass.email()),
    h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Use another account'))
}

/** First unlock on this device: signing in proves the password, but only the recovery phrase opens the vaults. */
function phraseScreen() {
  const err = h('div', { class: 'error', hidden: '' })
  const phrase = h('textarea', { rows: '3', autocomplete: 'off', spellcheck: 'false', autofocus: '' })
  const pw = h('input', { type: 'password', autocomplete: 'current-password' })
  const go = h('button', { class: 'primary', type: 'submit' }, 'Unlock')
  const form = h('form', { class: 'screen', style: 'padding:0;min-height:0' },
    h('label', {}, 'Recovery phrase', phrase), h('label', {}, 'Password', pw), err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      await pass.unlockWithPhrase(phrase.value, pw.value)
      await render()
    } catch (e) {
      err.textContent = errMessage((e as Error).message) || (e as Error).message
      err.removeAttribute('hidden')
      go.removeAttribute('disabled')
    }
  })
  show(lockup(), h('h1', {}, 'Unlock this device'),
    h('p', { class: 'sub' }, 'Enter your 12-word recovery phrase once. It is sealed on this device under your password, so later you only need the password.'),
    form, h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Cancel'))
}

function secondFactorScreen() {
  const err = h('div', { class: 'error', hidden: '' })
  const code = h('input', { type: 'text', inputmode: 'numeric', autocomplete: 'one-time-code', autofocus: '' })
  const go = h('button', { class: 'primary', type: 'submit' }, 'Verify')
  const form = h('form', { class: 'screen', style: 'padding:0;min-height:0' }, h('label', {}, 'Code', code), err, go)
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault()
    go.setAttribute('disabled', '')
    try {
      await pass.verifySecondFactor(code.value.trim())
      await render()
    } catch (e) {
      err.textContent = errMessage((e as Error).message) || (e as Error).message
      err.removeAttribute('hidden')
      go.removeAttribute('disabled')
    }
  })
  show(lockup(), h('h1', {}, 'Two-step check'), h('p', { class: 'sub' }, 'Enter the 6-digit code from your app, or a backup code.'), form,
    h('button', { class: 'link', onclick: async () => { await pass.signOut(); await render() } }, 'Cancel'))
}

async function vaultScreen() {
  let vaults: Vault[]
  try { vaults = await pass.vaults() } catch (e) {
    return show(lockup(), h('div', { class: 'error' }, (e as Error).message),
      h('button', { onclick: () => render() }, 'Try again'))
  }
  if (!vaults.length) {
    return show(lockup(), h('div', { class: 'empty' }, 'No vaults yet. Create your first one in the Beebeeb app.'), lockBtn())
  }
  const vault = vaults[0]!
  let rows: ItemRow[] = []
  let type: ItemType | 'all' = 'all'
  let q = ''
  try { rows = await pass.items(vault.id) } catch (e) {
    return show(lockup(), h('div', { class: 'error' }, (e as Error).message), h('button', { onclick: () => render() }, 'Try again'))
  }
  const list = h('div', { class: 'list' })
  const chips = h('div', { class: 'chips' })
  const draw = () => {
    chips.replaceChildren(...(['all', 'login', 'note'] as const).map((t) =>
      h('button', { class: 'chip' + (type === t ? ' on' : ''), onclick: () => { type = t; draw() } },
        t === 'all' ? 'All' : t === 'login' ? 'Logins' : 'Notes')))
    const shown = filterItems(rows, type, q)
    if (!shown.length) return list.replaceChildren(h('div', { class: 'empty' }, rows.length ? 'No result' : 'This vault is empty'))
    list.replaceChildren(...groupByLetter(shown).flatMap(([l, rs]) => [
      h('div', { class: 'letter' }, l),
      h('div', { class: 'group' }, ...rs.map((r) => h('button', { class: 'row', onclick: () => itemScreen(r, back) },
        tile(r.item.title), h('span', { class: 'txt' }, h('span', { class: 't' }, r.item.title), h('span', { class: 's' }, subtitle(r.item)))))),
    ]))
  }
  const search = h('input', { type: 'search', placeholder: 'Search' })
  search.addEventListener('input', () => { q = search.value; draw() })
  const back = () => vaultScreenDraw()
  const vaultScreenDraw = () => { show(top(), search, chips, list); draw() }
  const top = () => h('div', { class: 'bar' }, lockup(), lockBtn())
  vaultScreenDraw()
}

const lockBtn = () => h('button', { class: 'link', onclick: async () => { await pass.lock(); await render() } }, 'Lock')

function itemScreen(r: ItemRow, back: () => void) {
  const it: Item = r.item
  const revealed = new Set<string>()
  const draw = () => {
    const field = (id: string, name: string, value: string, hidden: boolean) =>
      h('div', { class: 'field' }, h('div', { class: 'k' }, name), h('div', { class: 'box' },
        h('div', { class: 'v' }, hidden && !revealed.has(id) ? '••••••••••••' : value),
        h('div', { class: 'actions' },
          ...(hidden ? [h('button', { onclick: () => { revealed.has(id) ? revealed.delete(id) : revealed.add(id); draw() } },
            revealed.has(id) ? 'Hide' : 'Reveal')] : []),
          h('button', { onclick: async () => { await navigator.clipboard.writeText(value); await pass.touch(); toast('Copied') } }, 'Copy'))))
    show(
      h('div', { class: 'bar' }, h('button', { class: 'link', onclick: back }, '‹ Back'), lockBtn()),
      h('div', { class: 'head' }, tile(it.title, true),
        h('div', {}, h('h1', {}, it.title), h('span', { class: 'tag' }, it.type === 'login' ? 'Login' : it.type === 'note' ? 'Note' : it.type))),
      ...it.fields.map((f) => field(f.id, f.name, f.value, f.kind === 'hidden')),
      ...it.urls.map((u, i) => field(`url${i}`, 'Website', u, false)),
      ...(it.notes ? [field('notes', 'Notes', it.notes, false)] : []),
      h('p', { class: 'sub' }, `Changed ${new Date(it.updated).toLocaleString()}`),
      h('p', { class: 'note' }, 'Encrypted on this device. Beebeeb can’t read this item.'),
    )
  }
  draw()
}

async function render() {
  const s = await pass.state()
  if (s === 'signed-out') await signInScreen()
  else if (s === 'locked') await unlockScreen()
  else await vaultScreen()
}

render().catch((e) => show(lockup(), h('div', { class: 'error' }, String(e))))
