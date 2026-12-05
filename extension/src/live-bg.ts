// Service worker side of live sync: the socket itself is ui/src/pass/live.ts (started by items() while unlocked, closed on lock).
// A change tells an open popup, which re-renders its list. Nothing but the vault id travels.
import { onVaultChanged } from '../../ui/src/pass/live.ts'

export const VAULT_CHANGED = 'bb-vault-changed'

/** `send` delivers to extension pages (chrome.runtime.sendMessage); a closed popup is no error. Returns the stop. */
export function listenLive(send: (m: { t: typeof VAULT_CHANGED; vaultId: string }) => Promise<unknown> | void): () => void {
  return onVaultChanged((vaultId) => { void Promise.resolve(send({ t: VAULT_CHANGED, vaultId })).catch(() => undefined) })
}
