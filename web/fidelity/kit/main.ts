// Component page for task 20: every Look A component in every state of frames 15, 17-19 and 23, in the real ui/ code.
// Build: bun run fidelity/kit/build.ts  (writes kit.js and kit.css next to index.html), then open index.html or serve this folder.
import { copyField, countdownRing, editField, favTile, typeIcon, typeMenu } from '../../../ui/src/app/ui.ts'
import { readablePassword } from '../../../ui/src/app/pwtext.ts'
import { copyText } from '../../../ui/src/app/clipboard.ts'
import { iconFor } from '../../../ui/src/app/icons.ts'
import { h, icon } from '../../../ui/src/app/dom.ts'
import type { PassApi } from '../../../ui/src/pass.ts'

const pass = { touch: async () => undefined } as unknown as PassApi
const PW = 'kX7#mQ4-vR9!tZ2@wB6'
const $ = (id: string) => document.getElementById(id)!
const theme = new URLSearchParams(location.search).get('theme')
if (theme === 'light' || theme === 'dark') document.documentElement.dataset.theme = theme

const copier = (label: string, text: string, secret: boolean) => () => copyText(pass, text, label, secret)

// Frame 17-19: the login detail fields.
$('detail').append(
  copyField({ icon: 'user', label: 'Username', value: 'guus@beebeeb.io', onCopy: copier('username', 'guus@beebeeb.io', false) }),
  copyField({ icon: 'key', label: 'Password', value: PW, secret: true, onCopy: copier('password', PW, true) }),
  copyField({ icon: 'lock', label: 'One-time code', value: '482 913', mono: true, secret: false, onCopy: copier('code', '482913', true),
    actions: [countdownRing(18, 30) as unknown as HTMLElement] }),
  copyField({ icon: 'globe', label: 'Website', value: 'tidewell.dev', onCopy: copier('website', 'tidewell.dev', false), actions: [h('span', { class: 'cf-ext' }, icon('link-out', 16))] }),
)
// Frame 23: the form fields.
const inp = (value: string, type = 'text') => { const i = h('input', { type, value, 'aria-label': 'field' }); i.value = value; return i }
$('form').append(
  editField({ icon: 'user', label: 'Email or username', input: inp('guus@beebeeb.io'), onCopy: async () => void navigator.clipboard.writeText('guus@beebeeb.io'),
    actions: [h('button', { class: 'cf-btn', type: 'button', 'aria-label': 'Clear' }, icon('x', 17))] }),
  editField({ icon: 'key', label: 'Password', input: inp(PW), onCopy: async () => void navigator.clipboard.writeText(PW),
    actions: [h('button', { class: 'cf-btn', type: 'button', 'aria-label': 'Generate' }, icon('refresh', 17))] }),
  editField({ icon: 'lock', label: 'Empty field (no copy icon)', input: inp('') , onCopy: async () => undefined }),
)
$('pw').append(readablePassword(PW))
$('pw-mono').append(readablePassword('0O1lI 7#4-9!2@6'))
// Type icons, favicon tiles, ring.
const types = ['login', 'note', 'card', 'identity', 'passkey', 'ssh'] as const
$('types').append(...types.map((t) => h('span', { class: 'kit-cell' }, typeIcon(t, 18), t)))
$('favs').append(
  favTile({ title: 'Tidewell' }, 40),
  favTile({ title: 'Note', type: 'note' }, 40),
  favTile({ title: 'Card', type: 'card' }, 40),
  favTile({ title: 'Tidewell' }, 28, iconFor('tidewell.dev')),
  favTile({ title: 'With icon' }, 40, Promise.resolve('data:image/svg+xml;utf8,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect width="40" height="40" fill="#0f766e"/><path d="M6 17q7-6 14 0t14 0M6 25q7-6 14 0t14 0" stroke="#fff" stroke-width="3" fill="none"/></svg>'))),
)
$('rings').append(...[30, 18, 5].map((s) => h('span', { class: 'kit-cell' }, countdownRing(s, 30) as unknown as HTMLElement, s + ' s')))
const plus = $('plus-btn')
plus.addEventListener('click', () => typeMenu(plus, (k) => { $('picked').textContent = 'picked: ' + k }))
$('read-clip').addEventListener('click', async () => { try { $('clip-now').textContent = JSON.stringify(await navigator.clipboard.readText()) } catch (e) { $('clip-now').textContent = 'unreadable: ' + String(e) } })
document.body.dataset.ready = '1'
