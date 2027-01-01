// The one-time "fill passwords in your browser" step (web) and the "linked to <email>" card (extension host).
// Both sit between "unlocked" and the vault. A failure to read a setting never blocks the vault: the step is skipped.
import { t } from '../i18n.ts'
import { EXTENSION_STORE, type ExtensionStore } from '../extension-store.ts'
import type { PassApi } from '../pass.ts'
import type { AppOptions } from './ctx.ts'
import { h, icon, lockup } from './dom.ts'

type Browser = 'chrome' | 'edge' | 'firefox'

/** The store the extension can be installed from in this browser, or undefined (other browser, or no URL yet). */
export function storeFor(opts: AppOptions, store: ExtensionStore = EXTENSION_STORE): { browser: Browser; url: string } | undefined {
  const b = opts.extension?.browser()
  if (b !== 'chrome' && b !== 'edge' && b !== 'firefox') return undefined
  const url = store[b]?.url
  return url ? { browser: b, url } : undefined
}

/** Settings link rule: web host, Chrome, Edge or Firefox with a store URL, extension not installed. Firefox has no id to ask, so its link always shows. */
export async function canInstall(opts: AppOptions, store: ExtensionStore = EXTENSION_STORE): Promise<{ browser: Browser; url: string } | undefined> {
  const s = storeFor(opts, store)
  if (!s) return undefined
  if (s.browser === 'firefox') return s
  try { return (await opts.extension!.installed()) ? undefined : s } catch { return undefined }
}

/** Onboarding step rule: the Settings rule, and the question was not answered on this device yet. */
export async function offerStep(pass: PassApi, opts: AppOptions, store: ExtensionStore = EXTENSION_STORE): Promise<{ browser: Browser; url: string } | undefined> {
  if (opts.host !== 'web' || !storeFor(opts, store)) return undefined // cheap checks first: no extension probe for hosts that cannot offer
  try { if ((await pass.getSetting('extOffer')) === 'done') return undefined } catch { return undefined }
  return canInstall(opts, store)
}

export function openStore(url: string): void { window.open(url, '_blank', 'noopener,noreferrer') }

/** Shows the step or the card when due and returns true (the vault waits for `render`); false = go on to the vault. */
export async function onboard(root: HTMLElement, pass: PassApi, opts: AppOptions, render: () => Promise<void>): Promise<boolean> {
  if (opts.host === 'extension') {
    try { if ((await pass.getSetting('extLinkedShown')) === 'done') return false } catch { return false }
    const email = (await pass.email().catch(() => '')) ?? ''
    linkedCard(root, pass, email, render)
    return true
  }
  const offer = await offerStep(pass, opts)
  if (!offer) return false
  extensionStep(root, pass, offer, render)
  return true
}

function shell(cls: string, ...kids: Node[]): HTMLElement {
  return h('div', { class: `auth onboard ${cls}` }, lockup(), h('div', { class: 'tile-ic' }, icon('login', 24)), ...kids)
}

export function extensionStep(root: HTMLElement, pass: PassApi, offer: { browser: Browser; url: string }, render: () => Promise<void>): void {
  const done = async (install: boolean) => {
    if (install) openStore(offer.url)
    try { await pass.setSetting('extOffer', 'done') } catch { /* the vault opens anyway */ }
    await render()
  }
  const install = h('button', { class: 'primary wide', type: 'button', 'data-testid': 'ext-install' }, t('onboard.install', { browser: t(`onboard.browser.${offer.browser}`) }))
  const later = h('button', { class: 'wide', type: 'button', 'data-testid': 'ext-later' }, t('onboard.later'))
  install.addEventListener('click', () => void done(true))
  later.addEventListener('click', () => void done(false))
  root.replaceChildren(shell('onb-step', h('h1', {}, t('onboard.title')), h('p', { class: 'sub' }, t('onboard.sub')), install, later))
}

export function linkedCard(root: HTMLElement, pass: PassApi, email: string, render: () => Promise<void>): void {
  const ok = h('button', { class: 'primary wide', type: 'button' }, t('onboard.linked.ok'))
  ok.addEventListener('click', async () => {
    try { await pass.setSetting('extLinkedShown', 'done') } catch { /* shown again next time at worst */ }
    await render()
  })
  root.replaceChildren(shell('onb-linked', h('h1', {}, t('onboard.linked.title', { email })), h('p', { class: 'sub' }, t('onboard.linked.sub')), ok))
}
