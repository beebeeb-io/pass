// CDP virtual authenticator for Chromium e2e (WebAuthn domain). Works on web pages and chrome-extension pages.
import type { BrowserContext, CDPSession, Page } from '@playwright/test'

export type VirtualAuth = { cdp: CDPSession; id: string }
export type VirtualCredential = { credentialId: string; isResidentCredential: boolean; rpId?: string; userHandle?: string; signCount: number }

/** Adds a CTAP2 internal authenticator with UV and resident-key support; `hasPrf` toggles the hmac-secret/PRF extension. */
export async function addVirtualAuthenticator(
  page: Page,
  opts: { hasPrf?: boolean; hasResidentKey?: boolean; isUserVerified?: boolean } = {},
): Promise<VirtualAuth> {
  const cdp = await (page.context() as BrowserContext).newCDPSession(page)
  await cdp.send('WebAuthn.enable', { enableUI: false })
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      ctap2Version: 'ctap2_1',
      transport: 'internal',
      hasResidentKey: opts.hasResidentKey ?? true,
      hasUserVerification: true,
      isUserVerified: opts.isUserVerified ?? true,
      automaticPresenceSimulation: true,
      hasPrf: opts.hasPrf ?? true,
    },
  })
  return { cdp, id: authenticatorId }
}

export async function removeVirtualAuthenticator(a: VirtualAuth): Promise<void> {
  await a.cdp.send('WebAuthn.removeVirtualAuthenticator', { authenticatorId: a.id }).catch(() => {})
  await a.cdp.send('WebAuthn.disable').catch(() => {})
}

export async function listCredentials(a: VirtualAuth): Promise<VirtualCredential[]> {
  const { credentials } = await a.cdp.send('WebAuthn.getCredentials', { authenticatorId: a.id })
  return credentials as VirtualCredential[]
}
