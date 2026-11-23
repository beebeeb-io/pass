import { expect, test } from 'bun:test'
import { mountApp } from '../src/app/app.ts'
import type { AppOptions, ExtensionHook } from '../src/app/ctx.ts'
import { canInstall, offerStep, storeFor } from '../src/app/onboard.ts'
import { en } from '../src/i18n/onboard.ts'
import { PassCore } from '../src/pass/core.ts'
import * as settings from '../src/pass/settings.ts'
import type { Env, PassApi } from '../src/pass/types.ts'

const STORE = { chrome: { id: 'c'.repeat(32), url: 'https://store.example/chrome' }, edge: { id: 'e'.repeat(32), url: 'https://store.example/edge' } }
const NO_URL = { chrome: { id: 'c', url: '' }, edge: { id: 'e', url: '' } }

const hook = (browser: 'chrome' | 'edge' | 'other', installed: boolean): ExtensionHook => ({ browser: () => browser, installed: async () => installed })
const web = (extension?: ExtensionHook): AppOptions => ({ host: 'web', accountUrl: 'x', extension })
const fakePass = (asked: boolean) => ({ getSetting: async (k: string) => (k === 'extOffer' && asked ? 'done' : '') }) as unknown as PassApi

test('show/skip matrix of the onboarding step', async () => {
  const offer = (o: AppOptions, asked = false, store = STORE) => offerStep(fakePass(asked), o, store)
  expect(await offer(web(hook('chrome', false)))).toEqual({ browser: 'chrome', url: STORE.chrome.url })
  expect(await offer(web(hook('edge', false)))).toEqual({ browser: 'edge', url: STORE.edge.url })
  expect(await offer(web(hook('chrome', true)))).toBeUndefined() // installed
  expect(await offer(web(hook('chrome', false)), true)).toBeUndefined() // already answered
  expect(await offer(web(hook('other', false)))).toBeUndefined() // other browser
  expect(await offer(web(hook('chrome', false)), false, NO_URL)).toBeUndefined() // no store URL yet
  expect(await offer(web(hook('edge', false)), false, { ...STORE, edge: { id: 'e', url: '' } })).toBeUndefined() // only the browser's own URL counts
  expect(await offer(web())).toBeUndefined() // no hook
  expect(await offer({ host: 'extension', accountUrl: 'x', extension: hook('chrome', false) })).toBeUndefined() // extension host never offers
  expect(await offerStep({ getSetting: async () => { throw new Error('kv') } } as unknown as PassApi, web(hook('chrome', false)), STORE)).toBeUndefined() // a failed read skips
})

test('the Settings rule is the same minus the asked flag', async () => {
  expect(await canInstall(web(hook('chrome', false)), STORE)).toEqual({ browser: 'chrome', url: STORE.chrome.url })
  expect(await canInstall(web(hook('chrome', true)), STORE)).toBeUndefined()
  expect(await canInstall(web(hook('other', false)), STORE)).toBeUndefined()
  expect(await canInstall(web(hook('chrome', false)), NO_URL)).toBeUndefined()
  expect(storeFor(web(), STORE)).toBeUndefined()
  const boom: ExtensionHook = { browser: () => 'chrome', installed: async () => { throw new Error('x') } }
  expect(await canInstall(web(boom), STORE)).toBeUndefined()
})

test('extOffer and extLinkedShown round-trip as KV settings', async () => {
  const kv: Record<string, unknown> = {}
  const env = { local: { get: async (ks: string[]) => Object.fromEntries(ks.filter((k) => k in kv).map((k) => [k, kv[k]])),
    set: async (o: Record<string, unknown>) => { Object.assign(kv, o) }, remove: async (ks: string[]) => { for (const k of ks) delete kv[k] } },
  scheduleLock() {}, cancelLock() {} } as unknown as Env
  const c = new PassCore(env)
  for (const k of ['extOffer', 'extLinkedShown'] as const) {
    expect(await settings.getSetting(c, k)).toBe('')
    await settings.setSetting(c, k, 'done')
    expect(kv[k]).toBe('done')
    expect(await settings.getSetting(c, k)).toBe('done')
    kv[k] = 'junk'
    expect(await settings.getSetting(c, k)).toBe('')
  }
})

// A minimal DOM so mountApp can draw: nodes keep their text and children.
class N {
  className = ''; textContent = ''; innerHTML = ''; children: unknown[] = []; attrs: Record<string, string> = {}
  get content() { return { firstChild: new N() } }
  append(...k: unknown[]) { this.children.push(...k) }
  replaceChildren(...k: unknown[]) { this.children = k }
  setAttribute(k: string, v: string) { this.attrs[k] = v }
  removeAttribute(k: string) { delete this.attrs[k] }
  addEventListener() {}
  text(): string { return this.textContent + this.children.map((c) => (typeof c === 'string' ? c : (c as N).text())).join(' ') }
}
function screen(state: string, o: { asked?: boolean; host?: 'web' | 'extension' } = {}) {
  ;(globalThis as any).document = { createElement: () => new N(), createElementNS: () => new N() }
  const reads: string[] = []
  const pass = {
    state: async () => state, email: async () => 'a@b.c', needsPhrase: async () => false,
    getSetting: async (k: string) => { reads.push(k); return o.asked ? 'done' : '' },
  } as unknown as PassApi
  const root = new N()
  const opts: AppOptions = { host: o.host ?? 'web', accountUrl: 'x', ...(o.host === 'extension' ? {} : { extension: hook('chrome', false) }) }
  return { pass, root, opts, reads }
}

test('mountApp: not-enabled never reaches the step', async () => {
  // EXTENSION_STORE is empty in a test build, so the step stays hidden: state routing alone is under test here.
  const u = screen('not-enabled')
  mountApp(u.root as unknown as HTMLElement, u.pass, u.opts)
  await new Promise((r) => setTimeout(r, 20))
  expect(u.root.text()).toContain("Pass isn't enabled")
  expect(u.root.text()).not.toContain(en['onboard.title']!)
  expect(u.reads).toEqual([]) // the step's settings were never even read
})

test('mountApp: the extension host shows the linked card once, then not', async () => {
  const first = screen('unlocked', { host: 'extension' })
  mountApp(first.root as unknown as HTMLElement, first.pass, first.opts)
  await new Promise((r) => setTimeout(r, 20))
  expect(first.root.text()).toContain('This browser is linked to a@b.c')
  const again = screen('unlocked', { host: 'extension', asked: true })
  // vaultApp is next and needs a full PassApi; it fails on the stub, which only proves the card is skipped.
  mountApp(again.root as unknown as HTMLElement, again.pass, again.opts)
  await new Promise((r) => setTimeout(r, 20))
  expect(again.root.text()).not.toContain('linked to')
})
