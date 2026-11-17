// Content script ↔ background protocol. Secrets only travel in `fill` (after a user click on the menu) and
// `submitted` (what the user just typed into the page).
export type Msg =
  | { t: 'list' }
  | { t: 'fill'; vaultId: string; id: string; any?: boolean }
  | { t: 'all' }
  | { t: 'generate' }
  | { t: 'submitted'; username: string; password: string }
  | { t: 'pending' }
  | { t: 'save' }
  | { t: 'dismiss' }
  | { t: 'never'; on: boolean }

export interface MenuItem { vaultId: string; id: string; title: string; sub: string; hosts?: string }
export interface Offer { kind: 'new' | 'update' | 'addurl'; username: string; title?: string; host?: string }
export interface Reply {
  ok: boolean
  error?: string
  never?: boolean
  state?: 'signed-out' | 'locked' | 'unlocked'
  items?: MenuItem[]
  data?: { username: string; password: string }
  password?: string
  offer?: Offer
}

/** Popup → service worker. The worker owns the session; the popup only ever holds what it displays. */
export const POPUP_OPS = ['state', 'email', 'signIn', 'verifySecondFactor', 'needsPhrase', 'unlockWithPhrase', 'unlock', 'touch', 'lock', 'signOut', 'vaults', 'items', 'totp', 'saveItem', 'createItem', 'deleteItem', 'generate', 'entropy', 'importPreview', 'importCommit', 'autoLockMinutes', 'setAutoLockMinutes', 'neverOfferList', 'setNeverOffer'] as const
export type PopupOp = (typeof POPUP_OPS)[number]
export interface PopupMsg { t: 'popup'; op: PopupOp; args: unknown[] }
export type PopupReply = { ok: true; value: unknown } | { ok: false; error: string }
