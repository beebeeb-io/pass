import { expect, test } from 'bun:test'
import { classify, formKind, fillableUrl, isNeverOffer } from '../src/detect.ts'
import { siteFit, siteRows, urlMatchesOtp } from '../src/list.ts'
import type { FieldInfo } from '../src/detect.ts'
import { decideSave, Pass } from '../src/pass.ts'
import type { Env, Item, ItemRow, KV, LoginMatch, SessionLike } from '../src/pass.ts'

const f = (o: Partial<FieldInfo>): FieldInfo =>
  ({ type: 'text', name: '', id: '', autocomplete: '', placeholder: '', label: '', maxLength: -1, ...o })

test('classifies login, sign-up, otp and ignores search', () => {
  expect(classify(f({ type: 'password', autocomplete: 'current-password' }))).toBe('password')
  expect(classify(f({ type: 'password', autocomplete: 'new-password' }))).toBe('new-password')
  expect(classify(f({ type: 'password', name: 'confirm_password' }))).toBe('new-password')
  expect(classify(f({ type: 'password', name: 'pass' }))).toBe('password')
  expect(classify(f({ type: 'email', name: 'email' }))).toBe('username')
  expect(classify(f({ name: 'login' }))).toBe('username')
  expect(classify(f({ autocomplete: 'one-time-code', maxLength: 6 }))).toBe('otp')
  expect(classify(f({ name: 'totp_code', maxLength: 6 }))).toBe('otp')
  expect(classify(f({ name: 'q', type: 'search' }))).toBe(null)
  expect(classify(f({ name: 'search_query' }))).toBe(null)
  expect(classify(f({ type: 'checkbox', name: 'user' }))).toBe(null)
})
test('login field words in the languages of Europe', () => {
  expect(classify(f({ type: 'password', label: 'Wachtwoord herhalen' }))).toBe('new-password')
  expect(classify(f({ type: 'password', label: 'Herhaal wachtwoord' }))).toBe('new-password')
  expect(classify(f({ type: 'password', label: 'Wachtwoord' }))).toBe('password')
  expect(classify(f({ type: 'password', label: 'Neues Passwort' }))).toBe('new-password')
  expect(classify(f({ type: 'password', label: 'Passwort' }))).toBe('password')
  expect(classify(f({ label: 'Kundennummer' }))).toBe('username')
  expect(classify(f({ type: 'password', label: 'Mot de passe' }))).toBe('password')
  expect(classify(f({ type: 'password', label: 'Confirmez le mot de passe' }))).toBe('new-password')
  expect(classify(f({ label: 'Identifiant' }))).toBe('username')
  expect(classify(f({ type: 'password', label: 'Contraseña' }))).toBe('password')
  expect(classify(f({ label: 'Nombre de usuario' }))).toBe('username')
  expect(classify(f({ label: 'Código de verificación', maxLength: 6 }))).toBe('otp')
  expect(classify(f({ label: 'Postcode' }))).toBe(null)
  expect(classify(f({ label: 'Zoeken', type: 'search' }))).toBe(null)
  expect(classify(f({ label: 'E-mailadres' }))).toBe('username')
})
test('form kind', () => {
  expect(formKind(['username', 'password'])).toBe('login')
  expect(formKind(['username', 'new-password', 'new-password'])).toBe('signup')
  expect(formKind(['username'])).toBe('none')
})
const fits = (saved: string, page: string) => siteFit({ urls: [saved] }, page)?.tier
test('site matching: one owner, https only, no look-alikes', () => {
  expect(fits('https://example.com', 'https://example.com/login')).toBe('page')
  expect(fits('https://example.com/admin', 'https://example.com/login')).toBe('host')
  expect(fits('example.com', 'https://accounts.example.com/')).toBe('site')
  expect(fits('accounts.example.com', 'https://www.example.com/')).toBe('site')
  expect(fits('*.example.com', 'https://accounts.example.com/')).toBe('site')
  expect(fits('https://*.example.com', 'https://example.com/')).toBe('page')
  expect(fits('*.co.uk', 'https://evil.co.uk/')).toBeUndefined()
  expect(fits('*.com', 'https://evil.com/')).toBeUndefined()
  expect(fits('*.github.io', 'https://evil.github.io/')).toBeUndefined()
  expect(fits('a.github.io', 'https://b.github.io/')).toBeUndefined()
  expect(fits('github.io', 'https://www.github.io/')).toBeUndefined() // www is a customer there
  expect(fits('www.github.io', 'https://github.io/')).toBeUndefined()
  expect(fits('wordpress.com', 'https://wordpress.com/log-in')).toBe('page')
  expect(fits('*.example.com', 'https://example.com.evil.io/')).toBeUndefined()
  expect(fits('https://example.com', 'https://example.com.evil.io/')).toBeUndefined()
  expect(fits('https://example.com', 'https://notexample.com/')).toBeUndefined()
  expect(fits('https://example.com', 'http://example.com/')).toBeUndefined()
  expect(fits('http://localhost:3000', 'http://localhost:3000/')).toBe('page')
  expect(fillableUrl('chrome://settings')).toBe(false)
})
test('the best website of an item counts, and rows go page, host, site, then the longest path', () => {
  expect(siteFit({ urls: ['a.example.com', 'example.com'] }, 'https://example.com/x')).toEqual({ tier: 'page', path: 0 })
  expect(siteFit({ urls: ['a.example.com'] }, 'https://example.com/x')).toEqual({ tier: 'site', path: 0, site: 'a.example.com' })
  const row = (id: string, url: string): ItemRow => ({ id, revision: 1, item: { type: 'login', title: id, urls: [url], notes: '', created: 1, updated: 1, fields: [] } })
  const rows = [row('a-site', 'id.example.com'), row('b-host', 'https://example.com/admin'), row('c-page', 'example.com'), row('d-path', 'example.com/team'), row('e-other', 'other.org')]
  expect(siteRows(rows, 'https://example.com/team/login').map((r) => r.id)).toEqual(['d-path', 'c-page', 'b-host', 'a-site'])
})
test('otp site match follows the iOS rule', () => {
  expect(urlMatchesOtp('https://example.com', 'https://account.example.com/2fa')).toBe(true)
  expect(urlMatchesOtp('https://account.example.com', 'https://example.com/')).toBe(false)
  expect(urlMatchesOtp('https://a.example.com', 'https://b.example.com/')).toBe(false)
  expect(urlMatchesOtp('example.co.uk', 'https://sso.example.co.uk/')).toBe(true)
  expect(urlMatchesOtp('bank.co.at', 'https://evil.co.at/')).toBe(false)
  expect(urlMatchesOtp('https://www.example.com', 'https://example.com/')).toBe(true)
  expect(urlMatchesOtp('www.example.com', 'https://www.example.com/')).toBe(true)
  expect(urlMatchesOtp('https://www.example.com', 'https://evil.com/')).toBe(false)
  expect(urlMatchesOtp('shop.myshopify.com', 'https://evil.myshopify.com/')).toBe(false)
  expect(urlMatchesOtp('example.com', 'https://example.com.evil.io/')).toBe(false)
  expect(urlMatchesOtp('example.com', 'https://notexample.com/')).toBe(false)
  expect(urlMatchesOtp('a.co.uk', 'https://b.co.uk/')).toBe(false)
  expect(urlMatchesOtp('a.github.io', 'https://b.github.io/')).toBe(false)
  expect(urlMatchesOtp('github.io', 'https://b.github.io/')).toBe(false)
  expect(urlMatchesOtp('example.com', 'http://sub.example.com/')).toBe(false)
  expect(urlMatchesOtp('com', 'https://evil.com/')).toBe(false)
  expect(urlMatchesOtp('wordpress.com', 'https://wordpress.com/')).toBe(true)
  expect(urlMatchesOtp('wordpress.com', 'https://evil.wordpress.com/')).toBe(false)
  expect(urlMatchesOtp('www.github.io', 'https://github.io/')).toBe(false)
  expect(urlMatchesOtp('http://localhost:3000', 'http://x.localhost:3000/')).toBe(true)
})
test('otp fields without hints: inputmode+maxlength and split boxes', () => {
  expect(classify(f({ inputMode: 'numeric', maxLength: 6 }))).toBe('otp')
  expect(classify(f({ inputMode: 'numeric', maxLength: 8 }))).toBe('otp')
  expect(classify(f({ inputMode: 'numeric', maxLength: 4 }))).toBe(null)
  expect(classify(f({ inputMode: 'numeric', maxLength: 9 }))).toBe(null)
  expect(classify(f({ inputMode: 'numeric', maxLength: -1 }))).toBe(null)
  expect(classify(f({ inputMode: 'numeric', maxLength: 6, name: 'zip' }))).toBe(null)
  expect(classify(f({ splitBox: true, maxLength: 1 }))).toBe('otp')
  expect(classify(f({ maxLength: 1 }))).toBe(null)
})
test('the security code on a bank card is never a one-time code', () => {
  expect(classify(f({ label: 'Sicherheitscode', maxLength: 4 }))).toBe(null)
  expect(classify(f({ autocomplete: 'cc-csc', label: 'Sicherheitscode' }))).toBe(null)
  expect(classify(f({ label: 'Einmalcode', maxLength: 6 }))).toBe('otp')
})
test('numeric user fields stay user fields', () => {
  expect(classify(f({ name: 'accountNumber', inputMode: 'numeric', maxLength: 8 }))).toBe('username')
  expect(classify(f({ inputMode: 'numeric', maxLength: 6, credsInForm: true }))).toBe(null)
  expect(classify(f({ inputMode: 'numeric', maxLength: 6, credsInForm: false }))).toBe('otp')
})
test('never-offer covers subdomains only of listed hosts', () => {
  expect(isNeverOffer(['bank.nl'], 'https://www.bank.nl/x')).toBe(true)
  expect(isNeverOffer(['bank.nl'], 'https://notbank.nl/')).toBe(false)
  expect(isNeverOffer([], 'https://bank.nl/')).toBe(false)
})

const login = (user: string, pw: string, id = 'a'): LoginMatch => ({ vaultId: 'v', row: { id, revision: 3, item: {
  type: 'login', title: 'Ex', urls: ['https://example.com'], notes: '', created: 1, updated: 1,
  fields: [{ id: 'u', name: 'Username', kind: 'text', value: user }, { id: 'p', name: 'Password', kind: 'hidden', value: pw }] } } })

test('save decision: new, update, none', () => {
  expect(decideSave([], 'me', 'pw')).toEqual({ kind: 'new' })
  expect(decideSave([login('me', 'old')], 'me', 'pw')).toMatchObject({ kind: 'update', itemId: 'a' })
  expect(decideSave([login('me', 'pw')], 'me', 'pw')).toEqual({ kind: 'none' })
  expect(decideSave([login('other', 'x')], 'me', 'pw')).toEqual({ kind: 'new' })
  expect(decideSave([], 'me', '')).toEqual({ kind: 'none' })
})
test('save decision with a login of another address of the site', () => {
  const near = (user: string, pw: string, id: string): LoginMatch => ({ ...login(user, pw, id), tier: 'host' })
  const far = (user: string, pw: string, id: string): LoginMatch => ({ ...login(user, pw, id), tier: 'site', site: 'id.example.com' })
  expect(decideSave([far('me', 'pw', 'f')], 'me', 'pw')).toEqual({ kind: 'none' })
  expect(decideSave([far('me', 'old', 'f')], 'me', 'pw')).toEqual({ kind: 'update', vaultId: 'v', itemId: 'f', title: 'Ex', savedFor: 'id.example.com' })
  expect(decideSave([far('me', 'old', 'f'), near('me', 'old', 'n')], 'me', 'pw')).toEqual({ kind: 'update', vaultId: 'v', itemId: 'n', title: 'Ex' })
  expect(decideSave([far('me', 'old', 'f')], '', 'pw')).toEqual({ kind: 'new' }) // no user name: never a login of another address
  expect(decideSave([far('', 'old', 'f')], '', 'pw')).toEqual({ kind: 'new' })
  expect(decideSave([far('me', 'old', 'f'), near('you', 'old', 'n')], '', 'pw')).toMatchObject({ kind: 'update', itemId: 'n' })
})

const kv = (): KV & { d: Record<string, any> } => {
  const d: Record<string, any> = {}
  return { d, get: async (k) => Object.fromEntries(k.filter((x) => x in d).map((x) => [x, d[x]])),
    set: async (i) => void Object.assign(d, i), remove: async (k) => void k.forEach((x) => delete d[x]) }
}
function setup() {
  const saved: any[] = []
  const items = [
    { id: 'a', revision: 3, deleted: false, item: login('me', 'old').row.item },
    { id: 'b', revision: 1, deleted: false, item: { ...login('x', 'y').row.item, title: 'Other', urls: ['https://other.org'] } },
  ]
  const sess: SessionLike = {
    createVault: async () => ({ id: 'v', revision: 1 }), updateVaultMeta: async () => 1, signOutRemote: async () => {},
    signIn: async () => 'signed_in', verifySecondFactor: async () => {}, lock() {}, signOut() {},
    isSignedIn: () => true, isUnlocked: () => true, async unlockWithRecoveryPhrase() {}, unlockSealed() {},
    listVaults: async () => [{ id: 'v', role: 'owner', revision: 1, name: 'P', icon: '' }],
    pullItems: async () => ({ revision: 1, items }),
    saveItem: async (v, id, item, base) => { saved.push({ v, id, item, base }); return base + 1 }, deleteItem: async () => 1,
  }
  const e: Env = { local: kv(), fetch: (async () => new Response('{}')) as any,
    makeSession: async () => sess, scheduleLock() {}, cancelLock() {}, writeClipboard: async () => {},
    generate: async (o) => 'x'.repeat(o.length) }
  return { p: new Pass(e), saved }
}

test('fill returns only the login for this site', async () => {
  const { p } = setup()
  await p.signIn('e', 'pw')
  expect((await p.matches('https://example.com/login')).map((m) => m.row.id)).toEqual(['a'])
  expect(await p.fillData('v', 'a', 'https://example.com/')).toEqual({ username: 'me', password: 'old' })
  await expect(p.fillData('v', 'b', 'https://example.com/')).rejects.toThrow() // other site's login
})
test('save writes a new login; update bumps from the current revision', async () => {
  const { p, saved } = setup()
  await p.signIn('e', 'pw')
  await p.saveLogin('https://new.site/signup', 'me', 'pw1')
  expect(saved[0].base).toBe(0)
  expect(saved[0].item.urls).toEqual(['https://new.site'])
  expect(saved[0].item.fields.map((x: any) => x.value)).toEqual(['me', 'pw1'])
  await p.updatePassword('https://example.com/', 'v', 'a', 'newpw')
  expect(saved[1]).toMatchObject({ id: 'a', base: 3 })
  expect(saved[1].item.fields.find((x: any) => x.id === 'p').value).toBe('newpw')
  expect(saved[1].item.fields.find((x: any) => x.id === 'u').value).toBe('me')
})
test('generate via adapter; never-offer list round-trips', async () => {
  const { p } = setup()
  expect((await p.generate()).length).toBe(20)
  await p.setNeverOffer('Bank.nl', true)
  await p.setNeverOffer('a.io', true)
  expect(await p.neverOfferList()).toEqual(['a.io', 'bank.nl'])
  expect(await p.setNeverOffer('bank.nl', false)).toEqual(['a.io'])
})
