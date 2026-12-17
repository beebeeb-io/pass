// Content script ↔ background protocol. Secrets only travel in `fill` (after a user click on the menu) and
// `submitted` (what the user just typed into the page).
import type { Role } from '../../ui/src/detect.ts'

export type Msg =
  | { t: 'list' }
  | { t: 'fill'; vaultId: string; id: string; at?: number }
  | { t: 'generate' }
  | { t: 'submitted'; username: string; password: string }
  | { t: 'pending' }
  | { t: 'save' }
  | { t: 'dismiss' }
  | { t: 'never'; on: boolean }
  | FrameMsg

export interface MenuItem { vaultId: string; id: string; title: string; sub: string; hosts?: string }
export interface Offer { kind: 'new' | 'update' | 'addurl'; username: string; title?: string; host?: string }
export interface Reply {
  ok: boolean
  error?: string
  never?: boolean
  state?: 'signed-out' | 'locked' | 'unlocked' | 'not-enabled'
  items?: MenuItem[]
  data?: { username: string; password: string }
  password?: string
  offer?: Offer
  open?: FrameOpen
}

// ---- In-page frame (28): extension/inpage.html hosts every in-page card; the page never holds vault data or a keystroke. ----
export type FrameCard = 'suggest' | 'locked' | 'save' | 'update' | 'otp'
/** What content.ts opens the frame with. It sets autoUnlock only for an isTrusted click or focus in a login field, and only the first time on the page. */
export interface FrameOpen { card: FrameCard; role: Role; gesture: 'click' | 'focus' | 'none'; autoUnlock: boolean; t0?: number }
/** Frame → content script (through the worker, which relays it to the tab's top frame). Nothing here reaches the page's DOM. */
export type FrameEvent =
  | { t: 'size'; h: number }
  | { t: 'shown' }
  | { t: 'close'; back?: boolean }
  | { t: 'never' }
  | { t: 'toast'; msg: string }
  | { t: 'fillFailed'; error?: string }
  | { t: 'fillPassword'; password: string }
  | { t: 'unlockTried'; outcome: 'ok' | 'cancelled' | 'failed' }
  /** Worker → content only: the login picked in the frame (the frame itself never holds it). */
  | { t: 'fill'; username: string; password: string; at?: number }
  | { t: 'otp'; code: string }
export type FrameMsg =
  | { t: 'frameOpen'; open: FrameOpen; token: string }
  | { t: 'frameInit'; token: string }
  | { t: 'frameEvent'; ev: FrameEvent }
  | { t: 'frameUnlock' }

/** Popup → service worker. The worker owns the session; the popup only ever holds what it displays. */
export const POPUP_OPS = ['state', 'email', 'signIn', 'verifySecondFactor', 'needsPhrase', 'unlockWithPhrase', 'unlock', 'touch', 'lock', 'signOut', 'vaults', 'items', 'totp', 'saveItem', 'createItem', 'deleteItem', 'generate', 'entropy', 'importPreview', 'importCommit', 'autoLockMinutes', 'setAutoLockMinutes', 'neverOfferList', 'setNeverOffer', 'createVault', 'renameVault', 'forgetDevice', 'staleKey', 'lockInfo', 'setPin', 'removePin', 'unlockWithPin', 'passkeyEnrollBegin', 'passkeyEnrollFinish', 'passkeyUnlockBegin', 'passkeyUnlockFinish', 'enrollPasskey', 'removePasskey', 'unlockWithPasskey', 'signInWithPasskey', 'online', 'lastSynced', 'linkStart', 'linkPoll', 'linkFinish', 'linkPending', 'linkApprove', 'linkDeny', 'signUpStart', 'signUpVerifyEmail', 'signUpAcceptTerms', 'signUpSetPassword', 'signUpPhrase', 'signUpConfirmWords', 'signUpFinish', 'recoverStart', 'recoverFinish', 'stepUp', 'changePassword', 'deviceError', 'deleteAccount', 'sessions', 'revokeSession', 'revokeOthers', 'devices', 'activity', 'updateVault', 'deleteVault', 'moveItem', 'purgeTrash', 'itemHistory', 'restoreRevision', 'attachUpload', 'attachDownload', 'attachDelete', 'usage', 'members', 'invite', 'invites', 'acceptInvite', 'approveInvite', 'fingerprint', 'setRole', 'removeMember', 'transferOwnership', 'leaveVault', 'shareItem', 'sharedItems', 'sendCreate', 'sendList', 'sendRevoke', 'sendOpen', 'healthReport', 'breachCheck', 'strength', 'exportEncrypted', 'exportCsv', 'emergencyList', 'emergencyInvite', 'emergencyConfirm', 'emergencyFingerprint', 'emergencySafety', 'emergencyRequest', 'emergencyDecide', 'emergencyOpen', 'travelState', 'travelSet', 'vaultTravelSafe', 'getSetting', 'setSetting', 'generatePassphrase', 'generatePin', 'sshKeygen', 'sshInspect', 'importFormats', 'guessImportFormat', 'pinValid', 'linkCancel', 'linkStartAnon', 'linkShortCode', 'linkFinishDevice', 'linkClaim', 'linkAnonReview', 'declineInvite', 'knowsEmail', 'revokeItemShare', 'myItemShares', 'markCompared', 'recordUse', 'lastUsed'] as const
/** Link to the Pass desktop app. Handled by the worker's desktop-pair, not by Pass. */
export const DESKTOP_OPS = ['desktopStatus', 'desktopPairStart', 'desktopPairConfirm', 'desktopPairCancel', 'desktopUnpair', 'unlockWithDesktop'] as const
/** Fill a login into the tab the user is on, picked from an extension page. Handled by the broker, not by Pass. */
export const PICK_OPS = ['pickTarget', 'fillPick', 'leave'] as const
export interface PickTarget { host: string; url: string }
/** Broker → content script (never the other way): the chosen login's fill data for the confirmed site. */
export interface FillPickMsg { t: 'fillpick'; origin: string; username: string; password: string }
export type PopupOp = (typeof POPUP_OPS)[number]
export interface PopupMsg { t: 'popup'; op: PopupOp | (typeof PICK_OPS)[number] | (typeof DESKTOP_OPS)[number]; args: unknown[] }
export type PopupReply = { ok: true; value: unknown } | { ok: false; error: string; attemptsLeft?: number }
