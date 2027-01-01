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

/** `hosts`: the address the login is saved for. In the list of a page only when that is another address of its site. */
export interface MenuItem { vaultId: string; id: string; title: string; sub: string; hosts?: string }
/** `savedFor`: the login to update is saved for this other address of the site. */
export interface Offer { kind: 'new' | 'update' | 'addurl' | 'refused'; username: string; title?: string; host?: string; savedFor?: string }
export interface Reply {
  ok: boolean
  error?: string
  never?: boolean
  state?: 'signed-out' | 'locked' | 'unlocked' | 'not-enabled'
  items?: MenuItem[]
  data?: { username: string; password: string }
  password?: string
  unsaved?: boolean
  readOnly?: boolean
  /** Locked reply of `list` / `listKind`: a desktop app is paired with this browser (the stored record). */
  desktop?: boolean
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
  | { t: 'hold' }
  | { t: 'toast'; msg: string }
  | { t: 'fillFailed'; error?: string }
  | { t: 'fillPassword'; password: string; unsaved?: boolean }
  | { t: 'unlockTried'; outcome: 'ok' | 'cancelled' | 'failed' }
  /** Worker → content only: the login picked in the frame (the frame itself never holds it). */
  | { t: 'fill'; username: string; password: string; at?: number }
  | { t: 'otp'; code: string }
export type FrameMsg =
  | { t: 'frameOpen'; open: FrameOpen; token: string }
  | { t: 'frameInit'; token: string }
  | { t: 'frameEvent'; ev: FrameEvent }
  | { t: 'frameUnlock' }
  | { t: 'frameCopy'; text: string }
  | { t: 'openPlans' }

/** Popup → service worker. The worker owns the session; the popup only ever holds what it displays. */
export const POPUP_OPS = ['state', 'email', 'signIn', 'verifySecondFactor', 'needsPhrase', 'unlockWithPhrase', 'unlock', 'touch', 'lock', 'signOut', 'vaults', 'items', 'unread', 'totp', 'saveItem', 'rebaseItem', 'createItem', 'deleteItem', 'generate', 'entropy', 'importPreview', 'importCommit', 'importContinue', 'importCancel', 'autoLockMinutes', 'setAutoLockMinutes', 'neverOfferList', 'setNeverOffer', 'createVault', 'renameVault', 'forgetDevice', 'staleKey', 'lockInfo', 'setPin', 'removePin', 'unlockWithPin', 'passkeyEnrollBegin', 'passkeyEnrollFinish', 'passkeyUnlockBegin', 'passkeyUnlockFinish', 'enrollPasskey', 'removePasskey', 'unlockWithPasskey', 'online', 'lastSynced', 'linkStart', 'linkPoll', 'linkFinish', 'linkPending', 'linkApprove', 'linkDeny', 'signUpStart', 'signUpVerifyEmail', 'signUpAcceptTerms', 'signUpSetPassword', 'signUpPhrase', 'signUpAcknowledgeSaved', 'signUpFinish', 'recoverStart', 'recoverFinish', 'stepUp', 'changePassword', 'deviceError', 'deleteAccount', 'sessions', 'revokeSession', 'revokeOthers', 'devices', 'activity', 'updateVault', 'deleteVault', 'moveItem', 'emptyOldTrash', 'itemHistory', 'restoreRevision', 'attachUpload', 'attachDownload', 'attachDelete', 'usage', 'members', 'invite', 'invites', 'acceptInvite', 'approveInvite', 'fingerprint', 'setRole', 'removeMember', 'transferOwnership', 'leaveVault', 'shareItem', 'sharedItems', 'sendCreate', 'sendList', 'sendRevoke', 'sendOpen', 'healthReport', 'healthLocal', 'breachCheck', 'strength', 'exportEncrypted', 'exportCsv', 'emergencyList', 'emergencyInvite', 'emergencyConfirm', 'emergencyCodes', 'emergencyFingerprint', 'emergencySafety', 'emergencyRequest', 'emergencyDecide', 'emergencyAccept', 'emergencyRemove', 'emergencyOpen', 'travelState', 'travelSet', 'vaultTravelSafe', 'getSetting', 'setSetting', 'generatePassphrase', 'generatePin', 'sshKeygen', 'sshInspect', 'importFormats', 'importSources', 'guessImportFormat', 'pinValid', 'linkCancel', 'linkStartAnon', 'linkShortCode', 'linkFinishDevice', 'linkClaim', 'linkAnonReview', 'declineInvite', 'knowsEmail', 'revokeItemShare', 'myItemShares', 'vaultInvites', 'markCompared', 'recordUse', 'lastUsed', 'revealKeyEntry', 'plan', 'hasCopy', 'openCopy', 'openExport', 'exportMissing', 'missedShares'] as const
/** Link to the Pass desktop app. Handled by the worker's desktop-pair, not by Pass. */
export const DESKTOP_OPS = ['desktopStatus', 'desktopPairStart', 'desktopPairConfirm', 'desktopPairCancel', 'desktopUnpair', 'unlockWithDesktop'] as const
/** Fill a login into the tab the user is on, picked from an extension page. Handled by the broker, not by Pass. */
export const PICK_OPS = ['pickTarget', 'fillPick', 'leave'] as const
export interface PickTarget { host: string; url: string }
/** Broker → content script (never the other way): the chosen login's fill data for the confirmed site. */
export interface FillPickMsg { t: 'fillpick'; origin: string; username: string; password: string }
export type PopupOp = (typeof POPUP_OPS)[number]
/** Big bytes in parts (parts.ts), from the vault tab and the popup only: partStart(size) -> id, partPut(id, offset, base64),
 *  partTake(id, offset) -> base64, partDrop(id). Offsets run in order. */
export const PART_OPS = ['partStart', 'partPut', 'partTake', 'partDrop'] as const
/** Bytes per part, 8 MiB as base64 (Chrome's limit for a message is 64 MiB). A multiple of 3, so no part but the last is padded. */
export const PART_BYTES = 6 * 1024 * 1024
/** The worker no longer holds these bytes: it was stopped, the vault was locked, or the page waited too long. */
export const PARTS_GONE = 'parts_gone'
/** Which argument of an op may be a PartRef: file bytes that were sent in parts before the call. */
export const PART_ARG: Partial<Record<string, number>> = { attachUpload: 4, importPreview: 1, importCommit: 2 }
export interface PartRef { part: string }
export interface PopupMsg { t: 'popup'; op: PopupOp | (typeof PICK_OPS)[number] | (typeof DESKTOP_OPS)[number] | (typeof PART_OPS)[number]; args: unknown[] }
/** `parts`: the value is that many bytes, to be taken in parts. `code`: a machine code the error object carried. */
export type PopupReply = { ok: true; value: unknown; parts?: { id: string; size: number } } | { ok: false; error: string; attemptsLeft?: number; code?: string }
