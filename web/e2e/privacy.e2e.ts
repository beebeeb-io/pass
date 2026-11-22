// No request carries a Send key, a PIN, or a plaintext item title (request interception).
import { expect, test } from '@playwright/test'
import { createItem, gotoSettings, openItem, recordRequests, rnd, signUpWithVault, typePin } from './lib/app.ts'
import { t } from './lib/t.ts'

test('no request carries a Send key, the PIN, or a plaintext title', async ({ page }) => {
  const reqs = recordRequests(page.context())
  await signUpWithVault(page, 'Vault-' + rnd())
  const title = 'Plain-Title-' + rnd()
  await createItem(page, 'shell.new.login', title, [[/^password/i, 'pw-' + rnd()]])
  await gotoSettings(page, t('settings.nav.autolock'))
  await page.getByRole('button', { name: t('settings.pin.set') }).click()
  const pin = '482916'
  await page.getByLabel(t('settings.pin.new')).fill(pin)
  await page.getByLabel(t('settings.pin.again')).fill(pin)
  await page.getByRole('button', { name: t('settings.pin.save') }).click()
  await page.getByRole('button', { name: t('settings.back') }).click()
  await openItem(page, title)
  await page.locator('article.item button.more:visible').first().click()
  await page.getByRole('menuitem', { name: t('item.act.send'), exact: true }).click()
  await page.getByRole('button', { name: t('send.form.create') }).click()
  const url = await page.getByLabel(t('send.ready.link')).inputValue().catch(async () => await page.getByText(/\/s\/[^#\s]+#\S+/).first().innerText())
  const key = url.split('#')[1]!
  await page.reload()
  await typePin(page, pin)
  const posted = reqs.all.filter((r) => r.method !== 'GET')
  expect(posted.length).toBeGreaterThan(0)
  for (const r of reqs.all) {
    const hay = r.url + '\n' + r.body
    expect(hay, `${r.method} ${r.url}`).not.toContain(key)
    expect(hay, `${r.method} ${r.url}`).not.toContain(title)
    if (!/auth|opaque|login|register|signup/i.test(r.url)) expect(hay, `${r.method} ${r.url}`).not.toContain(`"${pin}"`)
  }
})
