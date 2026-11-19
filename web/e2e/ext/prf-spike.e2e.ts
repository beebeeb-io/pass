// Wave-1 spike (pass-passkeys 02): does a WebAuthn PRF output reach (a) a localhost web page and (b) a chrome-extension
// page (vault.html)? Decides whether task 08/11 (extension unlock in the vault tab) can exist. Chromium only.
// Also proves the harness for 10/11: the built extension signs in on vault.html against the local API.
import { expect, test, type Page } from '@playwright/test'
import { addVirtualAuthenticator, listCredentials, removeVirtualAuthenticator } from '../lib/webauthn.ts'
import { launchExtension, type Launched } from './launch.ts'
import { signUpWithVault } from '../lib/app.ts'
import { t, tx } from '../lib/t.ts'

test.skip(({ browserName }) => browserName !== 'chromium', 'CDP virtual authenticator is Chromium only')

type Probe = { create: { enabled?: boolean; first?: number | null; error?: string }; get: { first?: number | null; error?: string } }

/** create() with no rp.id and PRF eval first, then get() with the same PRF input; reports presence and length only. */
async function probe(page: Page): Promise<Probe> {
  return page.evaluate(async () => {
    const eval_ = { prf: { eval: { first: new Uint8Array(32).fill(7) } } }
    const len = (r: unknown) => (r instanceof ArrayBuffer ? r.byteLength : null)
    const out: Probe = { create: {}, get: {} }
    let id: ArrayBuffer | undefined
    try {
      const c = (await navigator.credentials.create({
        publicKey: {
          rp: { name: 'Beebeeb Pass' },
          user: { id: new Uint8Array(16).fill(1), name: 'pass', displayName: 'Pass' },
          challenge: crypto.getRandomValues(new Uint8Array(32)),
          pubKeyCredParams: [{ type: 'public-key', alg: -7 }, { type: 'public-key', alg: -257 }],
          authenticatorSelection: { userVerification: 'required', residentKey: 'discouraged' },
          extensions: eval_ as AuthenticationExtensionsClientInputs,
        },
      })) as PublicKeyCredential
      id = c.rawId
      const ext = c.getClientExtensionResults() as { prf?: { enabled?: boolean; results?: { first?: ArrayBuffer } } }
      out.create = { enabled: ext.prf?.enabled, first: len(ext.prf?.results?.first) }
    } catch (e) {
      out.create = { error: String(e) }
      return out
    }
    try {
      const g = (await navigator.credentials.get({
        publicKey: {
          challenge: crypto.getRandomValues(new Uint8Array(32)),
          allowCredentials: [{ type: 'public-key', id }],
          userVerification: 'required',
          extensions: eval_ as AuthenticationExtensionsClientInputs,
        },
      })) as PublicKeyCredential
      const ext = g.getClientExtensionResults() as { prf?: { results?: { first?: ArrayBuffer } } }
      out.get = { first: len(ext.prf?.results?.first) }
    } catch (e) {
      out.get = { error: String(e) }
    }
    return out
  })
}

test('PRF on a localhost web page', async ({ page }) => {
  await page.goto('/')
  const on = await addVirtualAuthenticator(page, { hasPrf: true })
  const r = await probe(page)
  console.log('PRF web page hasPrf=true', JSON.stringify(r))
  expect(r.create.error).toBeUndefined()
  expect(r.get.error).toBeUndefined()
  expect(r.get.first).toBe(32)
  expect((await listCredentials(on)).length).toBe(1)
  await removeVirtualAuthenticator(on)

  const off = await addVirtualAuthenticator(page, { hasPrf: false })
  const n = await probe(page)
  console.log('PRF web page hasPrf=false', JSON.stringify(n))
  expect(n.create.first ?? null).toBeNull()
  expect(n.get.first ?? null).toBeNull()
  await removeVirtualAuthenticator(off)
})

for (const headless of [false, true]) {
  test.describe(`extension page, ${headless ? 'headless=new' : 'headed'}`, () => {
    let L: Launched
    test.beforeAll(async () => { L = await launchExtension({ headless }) })
    test.afterAll(async () => { await L?.close() })

    test('PRF on chrome-extension://<id>/vault.html', async () => {
      const page = await L.ctx.newPage()
      await page.goto(L.vaultUrl)
      await page.bringToFront()
      expect(new URL(page.url()).protocol).toBe('chrome-extension:')
      const on = await addVirtualAuthenticator(page, { hasPrf: true })
      const r = await probe(page)
      console.log(`PRF extension page ${headless ? 'headless' : 'headed'} hasPrf=true`, JSON.stringify(r))
      // The spike's answer: assert what Chromium actually does, so task 08/11 have a guard if this ever changes.
      expect(r.create.error, 'create() on the extension page').toBeUndefined()
      expect(r.get.error, 'get() on the extension page').toBeUndefined()
      expect(r.get.first, 'PRF result at get() on the extension page').toBe(32)
      await removeVirtualAuthenticator(on)

      const off = await addVirtualAuthenticator(page, { hasPrf: false })
      const n = await probe(page)
      console.log(`PRF extension page ${headless ? 'headless' : 'headed'} hasPrf=false`, JSON.stringify(n))
      expect(n.create.first ?? null).toBeNull()
      expect(n.get.first ?? null).toBeNull()
      await removeVirtualAuthenticator(off)
    })
  })
}

test('harness: vault tab signs in against the local API', async ({ page }) => {
  const acct = await signUpWithVault(page) // web page, fresh account (lib helpers, unedited)
  const L = await launchExtension({ headless: false })
  try {
    const v = await L.ctx.newPage()
    await v.goto(L.vaultUrl)
    const welcome = v.getByRole('button', { name: t('auth.welcome.signin') })
    if (await welcome.isVisible().catch(() => false)) await welcome.click()
    await v.getByLabel(t('auth.field.email')).fill(acct.email)
    await v.getByLabel(tx('auth.field.password')).fill(acct.password)
    await v.getByRole('button', { name: tx('auth.signin.submit') }).click()
    // a new browser profile has no keys: the 12 words come first
    const word1 = v.getByLabel(t('auth.phrase.word', { n: 1 }), { exact: true })
    if (await word1.waitFor({ timeout: 30_000 }).then(() => true, () => false)) {
      for (let i = 0; i < 12; i++) await v.getByLabel(t('auth.phrase.word', { n: i + 1 }), { exact: true }).fill(acct.phrase[i]!)
      await v.getByRole('button', { name: t('auth.phrase.submit') }).click()
    }
    await expect(v.getByRole('region', { name: t('itemlist.title') })).toBeVisible({ timeout: 60_000 })
  } finally {
    await L.close()
  }
})
