// Service worker side of live sync: the socket itself is ui/src/pass/live.ts (started by items() while unlocked, closed on lock).
// A change tells an open popup, which re-renders its list. Nothing but the vault id travels.
import { onVaultChanged, onUsageChanged } from '../../ui/src/pass/live.ts'

export const VAULT_CHANGED = 'bb-vault-changed'

/** `send` delivers to extension pages (chrome.runtime.sendMessage); a closed popup is no error. Returns the stop. */
export function listenLive(send: (m: { t: typeof VAULT_CHANGED; vaultId: string }) => Promise<unknown> | void): () => void {
  const fwd = (vaultId: string) => { void Promise.resolve(send({ t: VAULT_CHANGED, vaultId })).catch(() => undefined) }
  // A usage event re-renders the popup the same way (it re-reads Recent from the synced usage blob).
  const offs = [onVaultChanged(fwd), onUsageChanged(fwd)]
  return () => offs.forEach((f) => f())
}
