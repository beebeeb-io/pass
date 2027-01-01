import { expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'
import { classify, formKind } from '../../ui/src/detect.ts'
import type { FieldInfo } from '../../ui/src/detect.ts'
import { Pass } from '../../ui/src/pass.ts'
import type { Env, Item, KV, SessionLike } from '../../ui/src/pass.ts'
import { AUTOFILL_DEFAULT as AUTOFILL_DEFAULT_SETTINGS } from '../../ui/src/pass/settings.ts'
import { createBroker, newCard, readAutofill } from '../src/broker.ts'
import type { Host, Sender } from '../src/broker.ts'
import { clickSafe, fillableBox, opensMenu, cardValues, classifyFill, formCategory, formatExpiry, identityValues, luhn, normAutofill, parseExpiry } from '../src/detect.ts'

// ---- fixture page: every form of test/fixtures/fill.html gets the category a browser fill would act on ----
const fixture = readFileSync(new URL('./fixtures/fill.html', import.meta.url), 'utf8')
function forms(): Record<string, FieldInfo[]> {
  const out: Record<string, FieldInfo[]> = {}
  for (const m of fixture.matchAll(/<form id="(\w+)">([\s\S]*?)<\/form>/g)) {
    out[m[1]] = [...m[2].matchAll(/<input([^>]*)>/g)].map((i) => {
      const a = (n: string) => new RegExp(`${n}="([^"]*)"`).exec(i[1])?.[1] ?? ''
      return { type: a('type') || 'text', name: a('name'), id: '', autocomplete: a('autocomplete'), placeholder: a('placeholder'), label: '', maxLength: a('maxlength') ? +a('maxlength') : -1 }
    })
  }
  return out
}
test('fixture page: login, card, identity, otp and a lone newsletter email', () => {
  const f = forms()
  const cat = (id: string) => formCategory(f[id].map(classifyFill), f[id].some((x) => ['password', 'new-password'].includes(classify(x) ?? '')))
  expect(formKind(f.login.map(classify))).toBe('login')
  expect(cat('login')).toBe('none')
  expect(cat('card')).toBe('card')
  expect(f.card.map(classifyFill)).toEqual(['cc-number', 'cc-name', 'cc-exp', 'cc-csc'])
  expect(cat('identity')).toBe('identity')
  expect(f.identity.map(classifyFill)).toEqual(['given-name', 'family-name', 'email', 'tel', 'street', 'postal'])
  expect(f.otp.map(classify)).toEqual(['otp'])
  expect(cat('newsletter')).toBe('none')
})

const card: Item = { type: 'card', title: 'Visa', urls: [], notes: '', created: 1, updated: 2, tags: ['family'], fields: [
  { id: '1', name: 'Cardholder', kind: 'text', value: 'A Person' }, { id: '2', name: 'Number', kind: 'hidden', value: '4242 4242 4242 4242' },
  { id: '3', name: 'Expiry', kind: 'text', value: '2027-05' }, { id: '4', name: 'CVC', kind: 'hidden', value: '123' }] }
test('card and identity values by role, v2 sections included', () => {
  expect(cardValues(card)).toEqual({ 'cc-number': '4242424242424242', 'cc-name': 'A Person', 'cc-exp': '05/2027', 'cc-exp-month': '05', 'cc-exp-year': '2027', 'cc-csc': '123' })
  const id = identityValues({ fields: [{ name: 'Name', value: 'Ada Lovelace' }, { name: 'Email', value: 'a@b.c' }], sections: [{ fields: [{ name: 'Postal code', value: '1011' }, { name: 'City', value: 'Amsterdam' }] }] })
  expect(id).toMatchObject({ name: 'Ada Lovelace', 'given-name': 'Ada', 'family-name': 'Lovelace', email: 'a@b.c', postal: '1011', city: 'Amsterdam' })
})
test('expiry formats, luhn, autofill defaults', () => {
  expect(parseExpiry('5 / 27')).toEqual({ mm: '05', yyyy: '2027' })
  expect(parseExpiry('13/27')).toBeUndefined()
  expect(formatExpiry({ mm: '05', yyyy: '2027' }, 4)).toBe('0527')
  expect(formatExpiry({ mm: '05', yyyy: '2027' }, 7)).toBe('05/2027')
  expect(luhn('4242 4242 4242 4242'.replace(/ /g, ''))).toBe(true)
  expect(luhn('4242424242424241')).toBe(false)
  expect(normAutofill({ cards: true, identities: true, totp: 'x' })).toEqual({ logins: true, cards: false, identities: false, totp: true, savePrompt: true, fillOnClick: true, offerUpdate: true })
})
test('new card item', () => {
  expect(newCard('4242 4242 4242 4242', 'A', '05/27', '1').title).toBe('Card ending 4242')
})

// ---- broker ----
const EXT = 'abcdefghijklmnopabcdefghijklmnop'
const kv = (): KV => { const d: Record<string, any> = {}; return { get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])), set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) } }
const login = (title: string, url: string, extra: Partial<Item> = {}): Item => ({ type: 'login', title, urls: [url], notes: '', created: 1, updated: 2, fields: [
  { id: 'u', name: 'Username', kind: 'text', value: 'me' }, { id: 'p', name: 'Password', kind: 'hidden', value: 'pw-' + title }], ...extra })
async function setup() {
  const saved: any[] = []
  const rows = [
    { id: 'shop', item: login('Shop', 'https://shop.example', { totp: 'JBSWY3DP', tags: ['work'], favorite: true }) },
    { id: 'old', item: login('Old', 'https://shop.example', { totp: 'AAAA', trashed: 5 }) },
    { id: 'hub', item: login('A hub', 'https://github.com', { totp: 'JBSWY3DP' }) },
    { id: 'gist', item: { ...login('Gist', 'https://gist.github.com', { totp: 'JBSWY3DP' }), fields: [{ id: 'u', name: 'Username', kind: 'text', value: 'gister' }, { id: 'p', name: 'Password', kind: 'hidden', value: 'pw-gist' }] } as Item },
    { id: 'visa', item: card },
    { id: 'me', item: { type: 'identity', title: 'Me', urls: [], notes: '', created: 1, updated: 1, fields: [{ id: 'n', name: 'Name', kind: 'text', value: 'Ada Lovelace' }] } as Item },
  ].map((r) => ({ ...r, revision: 3, deleted: false }))
  let unlocked = true
  const sess = {
    createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {}, signIn: async () => 'signed_in', verifySecondFactor: async () => {},
    unlockWithRecoveryPhrase: async () => { unlocked = true }, unlockSealed: () => { unlocked = true }, lock: () => { unlocked = false }, signOut: () => {}, isSignedIn: () => true, isUnlocked: () => unlocked,
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }], pullItems: async () => ({ revision: 1, items: rows }),
    saveItem: async (v: string, id: string, item: any, rev: number) => { saved.push({ v, id, item, rev }); return rev + 1 }, deleteItem: async () => 1, free() {},
  } as SessionLike
  const local = kv() // the shared settings KV: Settings (pass.setSetting) writes it, the broker reads it
  const env: Env = { local, fetch: (async () => new Response('{}')) as any, makeSession: async () => sess, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {}, sealMasterKey: async () => new Uint8Array(),
    totpState: async (s: string) => ({ code: s === 'JBSWY3DP' ? '123456' : '000000', remaining: 10, period: 30, digits: 6 }) } as Env
  const pass = new Pass(env)
  await pass.signIn('a@b.c', 'pw'); await pass.unlockWithPhrase('x', 'pw')
  const host: Host = { extId: EXT, pageUrl: (p) => `chrome-extension://${EXT}/${p}`, store: kv(), settings: local, activeWebTab: async () => undefined, sendToTab: async () => ({ ok: true }) }
  const b = createBroker(pass, host)
  const web = (url: string): Sender => ({ id: EXT, url, frameId: 0, tab: { id: 7, url } })
  const call = (m: any, url = 'https://shop.example/pay') => new Promise<any>((res) => { if (!b.onMessage(m, web(url), res)) res('REFUSED') })
  return { call, saved, host, pass }
}

test('cards and identities are refused inline; a trashed login is neither listed nor offered a code', async () => {
  const { call } = await setup()
  for (const kind of ['card', 'identity']) {
    expect((await call({ t: 'listKind', kind })).ok).toBe(false) // refused by the broker
    expect((await call({ t: 'fillKind', kind, vaultId: 'v', id: kind === 'card' ? 'visa' : 'me' })).values).toBeUndefined()
  }
  const codes = await call({ t: 'listKind', kind: 'totp' })
  expect(codes.items.map((i: any) => i.id)).toEqual(['shop'])
  expect((await call({ t: 'fillKind', kind: 'totp', vaultId: 'v', id: 'shop' })).values).toEqual({ otp: '123456' })
  expect((await call({ t: 'fillKind', kind: 'totp', vaultId: 'v', id: 'old' })).ok).toBe(false)
  expect((await call({ t: 'fillKind', kind: 'totp', vaultId: 'v', id: 'shop' }, 'https://evil.example/')).ok).toBe(false) // other site
  expect((await call({ t: 'list' })).items.map((i: any) => i.id)).toEqual(['shop'])
})
test('a setting written through Settings changes what the broker does', async () => {
  const { call, host, pass } = await setup()
  expect((await call({ t: 'list' })).items.map((i: any) => i.id)).toEqual(['shop']) // default: on
  await pass.setSetting('autofill', { ...AUTOFILL_DEFAULT_SETTINGS, enabled: false, offerSave: false }) // exactly what the Settings view writes
  expect((await call({ t: 'listKind', kind: 'totp' })).off).toBe(true)
  expect((await call({ t: 'list' })).off).toBe(true)
  expect((await call({ t: 'fill', vaultId: 'v', id: 'shop' })).ok).toBe(false)
  expect((await call({ t: 'submitted', username: 'me', password: 'brand-new' })).offer).toBeUndefined()
  expect((await call({ t: 'submittedCard', number: '5555555555554444', name: '', exp: '', csc: '' })).offer).toBeUndefined()
  expect(await readAutofill(host.settings)).toMatchObject({ logins: false, cards: false, savePrompt: false })
  await pass.setSetting('autofill', { ...AUTOFILL_DEFAULT_SETTINGS, offerSave: false }) // fill back on, save prompt still off
  expect((await call({ t: 'list' })).items.map((i: any) => i.id)).toEqual(['shop'])
  expect((await call({ t: 'submitted', username: 'me', password: 'brand-new' })).offer).toBeUndefined()
  await pass.setSetting('autofill', { ...AUTOFILL_DEFAULT_SETTINGS })
  expect((await call({ t: 'submitted', username: 'me', password: 'brand-new' })).offer).toBeDefined()
})
test('save prompts: new card once, known card never; update goes through updatePassword', async () => {
  const { call, saved } = await setup()
  expect((await call({ t: 'submittedCard', number: '4242424242424242', name: 'A', exp: '05/27', csc: '1' })).offer).toBeUndefined() // already saved
  expect((await call({ t: 'submittedCard', number: '4242424242424241', name: 'A', exp: '05/27', csc: '1' })).offer).toBeUndefined() // fails luhn
  const o = await call({ t: 'submittedCard', number: '5555555555554444', name: 'B', exp: '01/30', csc: '9' })
  expect(o.offer).toEqual({ kind: 'newcard', title: 'Card ending 4444' })
  expect((await call({ t: 'pendingCard' })).offer?.kind).toBe('newcard')
  expect((await call({ t: 'saveCard' })).ok).toBe(true)
  expect(saved.at(-1)).toMatchObject({ rev: 0, item: { type: 'card', title: 'Card ending 4444' } })
  expect((await call({ t: 'saveCard' })).ok).toBe(false) // pending is gone
  expect((await call({ t: 'submitted', username: 'me', password: 'rotated' })).offer?.kind).toBe('update')
  expect((await call({ t: 'save' })).ok).toBe(true)
  expect(saved.at(-1)).toMatchObject({ id: 'shop', rev: 3, item: { totp: 'JBSWY3DP', tags: ['work'], favorite: true } })
  expect(saved.at(-1).item.fields.find((f: any) => f.id === 'p').value).toBe('rotated')
})

test('a login of another address of the site: offered with its address and filled; its code only on its own host and under it', async () => {
  const { call } = await setup()
  const gist = 'https://gist.github.com/login', hub = 'https://github.com/login', codes = { t: 'listKind', kind: 'totp' }
  const items = (await call({ t: 'list' }, gist)).items
  expect(items.map((i: any) => [i.id, i.hosts])).toEqual([['gist', undefined], ['hub', 'github.com']]) // this address first, then the rest of the site
  expect((await call({ t: 'fill', vaultId: 'v', id: 'hub' }, gist)).data).toEqual({ username: 'me', password: 'pw-A hub' })
  expect((await call({ t: 'list' }, hub)).items.map((i: any) => [i.id, i.hosts])).toEqual([['hub', undefined], ['gist', 'gist.github.com']])
  expect((await call(codes, gist)).items.map((i: any) => i.id).sort()).toEqual(['gist', 'hub'])
  for (const url of [hub, 'https://api.github.com/']) {
    expect((await call(codes, url)).items.map((i: any) => i.id)).toEqual(['hub'])
    expect((await call({ t: 'fillKind', kind: 'totp', vaultId: 'v', id: 'gist' }, url)).ok).toBe(false)
  }
  const other = await call({ t: 'fill', vaultId: 'v', id: 'hub' }, 'https://github.io/')
  expect(other).toEqual({ ok: false, error: 'no matching login for this site' })
})
test('after a fill of a login of another address nothing is asked; a changed password names that address', async () => {
  const { call, saved } = await setup()
  const api = 'https://api.github.com/login'
  expect((await call({ t: 'fill', vaultId: 'v', id: 'hub' }, api)).ok).toBe(true)
  expect(await call({ t: 'submitted', username: 'me', password: 'pw-A hub' }, api)).toEqual({ ok: true })
  expect((await call({ t: 'pending' }, api)).offer).toBeUndefined()
  expect(saved).toEqual([]) // no website added
  expect((await call({ t: 'submitted', username: 'me', password: 'rotated' }, api)).offer).toMatchObject({ kind: 'update', title: 'A hub', savedFor: 'github.com' })
  expect((await call({ t: 'pending' }, api)).offer).toMatchObject({ kind: 'update', savedFor: 'github.com' })
  expect((await call({ t: 'save' }, api)).ok).toBe(true)
  expect(saved.at(-1)).toMatchObject({ id: 'hub', rev: 3, item: { urls: ['https://github.com'] } })
  // The login of the address itself goes first, and is not said to be of another one.
  expect((await call({ t: 'submitted', username: 'gister', password: 'rotated' }, 'https://gist.github.com/')).offer).toEqual({ kind: 'update', title: 'Gist', username: 'gister', host: 'gist.github.com' })
})

test('inline menu gates', () => {
  const ok = { visibility: 'visible', opacity: '1', display: 'block' }
  expect(fillableBox(100, 20, [ok])).toBe(true)
  expect(fillableBox(100, 20, [{ ...ok, opacity: '0' }, ok])).toBe(false) // transparent input
  expect(fillableBox(100, 20, [ok, { ...ok, opacity: '0' }])).toBe(false) // transparent ancestor
  expect(fillableBox(0, 0, [ok])).toBe(false)
  expect(opensMenu('focusin', true)).toBe(false) // scripted or not, focus alone never opens it
  expect(opensMenu('pointerdown', false)).toBe(false)
  expect(opensMenu('pointerdown', true)).toBe(true)
  expect(clickSafe(100, ['1'], true)).toBe(false) // too soon
  expect(clickSafe(600, ['1', '0.5'], true)).toBe(false) // overlay with opacity
  expect(clickSafe(600, ['1'], false)).toBe(false) // covered
  expect(clickSafe(600, ['1', '1'], true)).toBe(true)
  expect(clickSafe(600, ['1'], true, [{ filter: 'opacity(0)', clipPath: 'none' }])).toBe(false)
  expect(clickSafe(600, ['1'], true, [{ filter: 'none', clipPath: 'inset(100%)' }])).toBe(false)
  expect(clickSafe(600, ['1'], true, [{ filter: 'none', clipPath: 'none' }])).toBe(true)
})

// ---- pass-ext-feel 33: the three autofill switches ----
const AF = AUTOFILL_DEFAULT_SETTINGS
test('fillOnClick off: no click-to-fill card (list and fill answer off); logins still on elsewhere', async () => {
  const { call, pass } = await setup()
  expect((await call({ t: 'list' })).items.map((i: any) => i.id)).toEqual(['shop'])
  await pass.setSetting('autofill', { ...AF, fillOnClick: false })
  expect((await call({ t: 'list' })).off).toBe(true)
  expect((await call({ t: 'fill', vaultId: 'v', id: 'shop' })).ok).toBe(false)
  expect((await call({ t: 'listKind', kind: 'totp' })).items.map((i: any) => i.id)).toEqual(['shop'])
})
test('suggestOtp off: no one-time code suggestion or fill; the login list stays', async () => {
  const { call, pass } = await setup()
  await pass.setSetting('autofill', { ...AF, suggestOtp: false })
  expect((await call({ t: 'listKind', kind: 'totp' })).off).toBe(true)
  expect((await call({ t: 'fillKind', kind: 'totp', vaultId: 'v', id: 'shop' })).values).toBeUndefined()
  expect((await call({ t: 'list' })).items.map((i: any) => i.id)).toEqual(['shop'])
})
test('offerUpdate off: no update prompt (submit or pending); a new login is still offered', async () => {
  const { call, pass } = await setup()
  expect((await call({ t: 'submitted', username: 'me', password: 'rotated' })).offer?.kind).toBe('update')
  await pass.setSetting('autofill', { ...AF, offerUpdate: false })
  expect((await call({ t: 'submitted', username: 'me', password: 'rotated' })).offer).toBeUndefined()
  expect((await call({ t: 'pending' })).offer).toBeUndefined()
  expect((await call({ t: 'submitted', username: 'other', password: 'brand-new' })).offer?.kind).toBe('new')
})
