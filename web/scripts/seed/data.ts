// Dev-only seed content in the Beebeeb Pass import format (a password-zipped beebeeb-pass.json): full control over item
// types, favourites, pinned, trash, archive, tags and passkeys. Nothing here is a real credential.
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

type Fld = [name: string, kind: string, value: string]
type Opts = { fav?: boolean; pinned?: boolean; trashed?: boolean; archived?: boolean; notes?: string; totp?: boolean; passkey?: boolean; urls?: string[]; tags?: string[]; expires?: string; pw?: string }
const T0 = 1_700_000_000_000
let n = 0
const id = () => `00000000-0000-4000-8000-${String(++n).padStart(12, '0')}`
const item = (type: string, title: string, fields: Fld[], o: Opts = {}) => {
  const created = T0 + n * 86_400_000
  return {
    id: id(),
    item: {
      v: 2, type, title, created, updated: created + 3_600_000,
      fields: fields.map(([name, kind, value]) => ({ id: id(), name, kind, value })), sections: [], urls: o.urls ?? [],
      ...(o.totp ? { totp: 'otpauth://totp/Seed?secret=JBSWY3DPEHPK3PXP&issuer=Seed' } : {}), notes: o.notes ?? '', tags: o.tags ?? [],
      favorite: !!o.fav, pinned: !!o.pinned, ...(o.archived ? { archived: Date.now() - 5 * 86_400_000 } : {}), ...(o.trashed ? { trashed: Date.now() - 2 * 86_400_000 } : {}),
      ...(o.expires ? { expires: o.expires } : {}),
      passkeys: o.passkey ? [{ id: id(), rp_id: new URL(o.urls![0]!).host, user_name: String(fields[0]![2]), user_handle: 'dTE', credential_id: 'Y3JlZDE', key: 'ZmFrZS1rZXk=', alg: -7, created }] : [],
      attachments: [],
    },
  }
}
const login = (title: string, host: string, user: string, o: Opts = {}) =>
  item('login', title, [['Username', 'text', user], ['Password', 'hidden', o.pw ?? `pw-${host.split('.')[0]}-${n + 1}-Zx9!`]], { ...o, urls: o.urls ?? [`https://${host}`] })
const passkey = (title: string, host: string, user: string, o: Opts = {}) => item('passkey', title, [['Username', 'text', user]], { ...o, passkey: true, urls: [`https://${host}`] })
const card = (title: string, last4: string, o: Opts = {}) =>
  item('card', title, [['Cardholder', 'text', 'Ada Lovelace'], ['Number', 'hidden', `41111111111${last4}`], ['Expiry', 'month', '2029-08'], ['CVC', 'hidden', '737'], ['PIN', 'pin', '4821']], { ...o, expires: '2029-08' })
const note = (title: string, text: string, o: Opts = {}) => item('note', title, [], { ...o, notes: text })
const ident = (title: string, first: string, city: string, o: Opts = {}) =>
  item('identity', title, [['Full name', 'text', `${first} Lovelace`], ['Email', 'email', `${first.toLowerCase()}@example.com`], ['Phone', 'phone', '+31 6 12345678'],
    ['Birth date', 'date', '1990-04-12'], ['Address', 'multiline', `Keizersgracht 1\n1015 AA ${city}`], ['Company', 'text', '']], o)
const other = (type: string, title: string, fields: Fld[], o: Opts = {}) => item(type, title, fields, o)

/** 42 items over three vaults (one import file per vault): every type, 6 favourites, 3 pinned, 3 trashed, 1 archived. */
export const VAULTS: { name: string; items: unknown[] }[] = [
  { name: 'Personal', items: [
    login('Northwind Mail', 'mail.example.com', 'ada', { fav: true, totp: true, pinned: true }),
    login('Bank of Utrecht', 'bank.example.com', 'ada.l', { fav: true, totp: true, notes: 'Savings and joint account.', tags: ['finance'] }),
    login('Streamflix', 'streamflix.example.com', 'ada'),
    login('Old forum', 'forum.example.com', 'ada99', { trashed: true }),
    passkey('Cloud Notes passkey', 'notes.example.com', 'ada', { fav: true }),
    passkey('Gitforge passkey', 'gitforge.example.com', 'ada-dev'),
    card('Visa personal', '4242', { fav: true, pinned: true }),
    card('Amex travel', '0005'),
    note('Passport scan locations', 'Fireproof box, second shelf.', { pinned: true }),
    ident('Ada (home)', 'Ada', 'Utrecht'),
    other('wifi', 'Home Wi-Fi', [['Network name (SSID)', 'text', 'Lovelace-5G'], ['Password', 'hidden', 'blue-orchid-lamp-4821'], ['Security', 'text', 'WPA3']]),
    other('password', 'Router admin password', [['Password', 'hidden', 'Rt!9-kx2-Qp7']]),
  ] },
  { name: 'Work', items: [
    login('Northwind CRM', 'crm.example.com', 'ada@work', { totp: true }),
    login('Issue tracker', 'issues.example.com', 'ada'),
    login('Cloud console', 'console.example.com', 'ada-ops', { totp: true, fav: true }),
    login('Payroll portal', 'payroll.example.com', 'ada.l'),
    login('Legacy intranet', 'intranet.example.com', 'ada', { trashed: true }),
    passkey('Issue tracker passkey', 'issues.example.com', 'ada'),
    card('Company Mastercard', '1111'),
    card('Expense card', '9995', { archived: true }),
    note('Onboarding checklist', '1. Laptop\n2. VPN\n3. Passkeys'),
    note('On-call runbook', 'Page the secondary after 10 minutes.'),
    ident('Ada (work)', 'Ada', 'Amsterdam'),
    other('api_credential', 'Cloud API key', [['Key ID', 'text', 'AKIASEED000000000'], ['Secret', 'hidden', 'seed-secret-0000-aaaa-bbbb'], ['Endpoint', 'url', 'https://api.example.com']]),
    // password-health fixtures (pf-201): each flags one category of core's check; the rest of the data stays clean
    login('Team wiki', 'wiki.example.com', 'ada', { pw: 'Shared-Team-Pw-7!kq' }), // reused with Team chat
    login('Team chat', 'chat.example.com', 'ada', { pw: 'Shared-Team-Pw-7!kq' }),
    login('Guest Wi-Fi portal', 'guest.example.com', 'ada', { pw: 'password1' }), // weak
    // No "older than a year" fixture: import stamps created/updated with now (needs Rust), so health-old stays empty.
    // Contact E (not B) holds the REQUESTED emergency grant so the existing "B active" emergency state is unchanged.
    login('Old CMS', 'cms.example.com', 'ada', { urls: ['http://cms.example.com'] }), // http, not https
    login('Gitforge account', 'github.com', 'ada-dev'), // host on core's two-factor list, no one-time code saved
    login('Forum (leaked)', 'leaked.example.com', 'ada', { pw: '123456789' }), // its SHA-1 prefix F7C3B is in the local pwned corpus
    other('ssh', 'Build server', [['Host', 'text', 'build.example.com'], ['User', 'text', 'ada'], ['Password', 'hidden', ''], ['Fingerprint', 'text', 'SHA256:seedfingerprintseedfingerprintseedfingerp']]),
  ] },
  { name: 'Family', items: [
    login('Family photos', 'photos.example.com', 'family', { totp: true, fav: true }),
    login('School portal', 'school.example.com', 'ada'),
    login('Energy provider', 'energy.example.com', 'ada'),
    login('Old shop', 'shop.example.com', 'ada', { trashed: true }),
    passkey('School portal passkey', 'school.example.com', 'ada'),
    card('Joint account card', '3782'),
    note('Emergency numbers', 'GP 030 000 0000\nVet 030 111 1111'),
    note('Holiday plan', 'Flights booked, hotel pending.'),
    ident('Grace (child)', 'Grace', 'Utrecht'),
    other('passport', 'Passport (Grace)', [['Full name', 'text', 'Grace Lovelace'], ['Number', 'text', 'NX1234567'], ['Country', 'text', 'NL'], ['Issued', 'date', '2024-02-01'], ['Expires', 'date', '2034-02-01']]),
    other('driver_licence', 'Driver licence (Ada)', [['Full name', 'text', 'Ada Lovelace'], ['Number', 'text', '5123456789'], ['Country', 'text', 'NL'], ['Issued', 'date', '2021-06-15'], ['Expires', 'date', '2031-06-15']]),
  ] },
]

/** Writes the vault as a password-zipped Beebeeb Pass file (needs the `zip` CLI) and returns its path. The password is a dev constant. */
export const FILE_PASSWORD = 'seed-file-password-dev'
export function writeBeebeebFile(dir: string, v: { name: string; items: unknown[] }): string {
  const work = mkdtempSync(join(tmpdir(), 'pf-seed-'))
  try {
    writeFileSync(join(work, 'beebeeb-pass.json'), JSON.stringify({ format: 'beebeeb-pass', version: 1, vaults: [{ id: id(), name: v.name, icon: 'lock', items: v.items }] }))
    const out = join(dir, `seed-${v.name}.zip`)
    rmSync(out, { force: true })
    execFileSync('zip', ['-q', '-j', '-P', FILE_PASSWORD, out, join(work, 'beebeeb-pass.json')])
    return out
  } finally { rmSync(work, { recursive: true, force: true }) }
}
