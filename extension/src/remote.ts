// Popup-side proxy for the service worker's Pass: same API, every call is a message.
import type { PassApi } from '../../ui/src/pass.ts'
import type { PopupMsg, PopupReply } from './messages.ts'
import { enrollPasskeyFlow, unlockPasskeyFlow } from '../../ui/src/pass/passkey-flow.ts'
import { browserWebauthn } from '../../ui/src/pass/webauthn.ts'
import type { Webauthn } from '../../ui/src/pass/types.ts'

function toB64(d: Uint8Array | string): string {
  if (typeof d === 'string') return d
  let s = ''
  for (let i = 0; i < d.length; i += 0x8000) s += String.fromCharCode(...d.subarray(i, i + 0x8000))
  return btoa(s)
}

function fromB64(v: unknown): Uint8Array {
  if (v instanceof Uint8Array) return v
  if (typeof v !== 'string') throw new Error('expected base64 bytes')
  return Uint8Array.from(atob(v), (c) => c.charCodeAt(0))
}

/** Fire-and-forget "the popup / vault tab was left": the worker locks when the auto-lock setting is Immediately. */
export const leaveSignal = (): Promise<unknown> => chrome.runtime.sendMessage({ t: 'popup', op: 'leave', args: [] } satisfies PopupMsg)

/** `wa` is injectable for tests; the real one is navigator.credentials, which only a page (the vault tab) has. */
export function remotePass(wa: Webauthn = browserWebauthn): PassApi {
  const call = async (op: PopupMsg['op'], ...args: unknown[]) => {
    const r = (await chrome.runtime.sendMessage({ t: 'popup', op, args } satisfies PopupMsg)) as PopupReply | undefined
    if (!r) throw new Error('Beebeeb Pass is not responding')
    if (!r.ok) throw Object.assign(new Error(r.error), typeof r.attemptsLeft === 'number' ? { attemptsLeft: r.attemptsLeft } : {})
    return r.value as any
  }
  const api: PassApi = {
    pickTarget: () => call('pickTarget'),
    fillPick: (v, i, h) => call('fillPick', v, i, h),
    state: () => call('state'),
    email: () => call('email'),
    signIn: (e, p) => call('signIn', e, p),
    verifySecondFactor: (c) => call('verifySecondFactor', c),
    needsPhrase: () => call('needsPhrase'),
    unlockWithPhrase: (ph, p) => call('unlockWithPhrase', ph, p),
    unlock: (p) => call('unlock', p),
    touch: () => call('touch'),
    lock: () => call('lock'),
    signOut: () => call('signOut'),
    vaults: () => call('vaults'),
    items: (v) => call('items', v),
    totp: (s) => call('totp', s),
    recordUse: (v, i, k, at) => call('recordUse', v, i, k, at).catch(() => undefined),
    lastUsed: (v) => call('lastUsed', v).catch(() => ({})),
    saveItem: (v, i, it, r) => call('saveItem', v, i, it, r),
    createItem: (v, it) => call('createItem', v, it),
    deleteItem: (v, i, r) => call('deleteItem', v, i, r),
    generate: (o) => call('generate', o),
    entropy: (o) => call('entropy', o),
    importPreview: (f, d) => call('importPreview', f, toB64(d)),
    importCommit: (v, f, d) => call('importCommit', v, f, toB64(d)),
    autoLockMinutes: () => call('autoLockMinutes'),
    setAutoLockMinutes: (m) => call('setAutoLockMinutes', m),
    neverOfferList: () => call('neverOfferList'),
    setNeverOffer: (h, on) => call('setNeverOffer', h, on),
    createVault: (n) => call('createVault', n),
    renameVault: (v, n, r) => call('renameVault', v, n, r),
    forgetDevice: () => call('forgetDevice'),
    staleKey: () => call('staleKey'),
    lockInfo: () => call('lockInfo'),
    setPin: (pin) => call('setPin', pin),
    removePin: () => call('removePin'),
    unlockWithPin: (pin) => call('unlockWithPin', pin),
    passkeyEnrollBegin: () => call('passkeyEnrollBegin'),
    passkeyEnrollFinish: (id, prf) => call('passkeyEnrollFinish', id, toB64(prf)),
    passkeyUnlockBegin: (id) => call('passkeyUnlockBegin', id),
    passkeyUnlockFinish: (prf) => call('passkeyUnlockFinish', toB64(prf)),
    enrollPasskey: () => enrollPasskeyFlow(api, wa),
    removePasskey: () => call('removePasskey'),
    unlockWithPasskey: () => unlockPasskeyFlow(api, wa),
    signInWithPasskey: (email) => call('signInWithPasskey', email),
    online: () => call('online'),
    lastSynced: () => call('lastSynced'),
    linkStart: (deviceName) => call('linkStart', deviceName),
    linkPoll: (linkId) => call('linkPoll', linkId),
    linkFinish: (linkId, password) => call('linkFinish', linkId, password),
    linkPending: () => call('linkPending'),
    linkApprove: (linkId, code) => call('linkApprove', linkId, code),
    linkDeny: (linkId) => call('linkDeny', linkId),
    linkStartAnon: (deviceName) => call('linkStartAnon', deviceName),
    linkShortCode: (linkId) => call('linkShortCode', linkId),
    linkFinishDevice: (linkId) => call('linkFinishDevice', linkId),
    linkClaim: (scanned, code) => call('linkClaim', scanned, code),
    linkAnonReview: (linkId, code) => call('linkAnonReview', linkId, code),
    linkCancel: (linkId) => { void call('linkCancel', linkId).catch(() => undefined) },
    signUpStart: (email) => call('signUpStart', email),
    signUpVerifyEmail: (code) => call('signUpVerifyEmail', code),
    signUpAcceptTerms: () => call('signUpAcceptTerms'),
    signUpSetPassword: (password) => call('signUpSetPassword', password),
    signUpPhrase: () => call('signUpPhrase'),
    signUpConfirmWords: (words) => call('signUpConfirmWords', words),
    signUpFinish: (deviceName) => call('signUpFinish', deviceName),
    recoverStart: (email, phrase) => call('recoverStart', email, phrase),
    recoverFinish: (newPassword) => call('recoverFinish', newPassword),
    stepUp: (password) => call('stepUp', password),
    changePassword: (current, next, signOutOthers) => call('changePassword', current, next, signOutOthers),
    deviceError: () => call('deviceError'),
    deleteAccount: (confirmToken) => call('deleteAccount', confirmToken),
    sessions: () => call('sessions'),
    revokeSession: (id) => call('revokeSession', id),
    revokeOthers: () => call('revokeOthers'),
    devices: () => call('devices'),
    activity: (cursor) => call('activity', cursor),
    updateVault: (vaultId, meta, baseRevision) => call('updateVault', vaultId, meta, baseRevision),
    deleteVault: (vaultId, baseRevision) => call('deleteVault', vaultId, baseRevision),
    moveItem: (fromVaultId, toVaultId, itemId) => call('moveItem', fromVaultId, toVaultId, itemId),
    purgeTrash: (vaultId, olderThanMs) => call('purgeTrash', vaultId, olderThanMs),
    itemHistory: (vaultId, itemId) => call('itemHistory', vaultId, itemId),
    restoreRevision: (vaultId, itemId, revision) => call('restoreRevision', vaultId, itemId, revision),
    attachUpload: (vaultId, itemId, name, mime, data) => call('attachUpload', vaultId, itemId, name, mime, toB64(data)),
    attachDownload: (vaultId, itemId, attachmentId) => call('attachDownload', vaultId, itemId, attachmentId).then(fromB64),
    attachDelete: (vaultId, itemId, attachmentId) => call('attachDelete', vaultId, itemId, attachmentId),
    usage: () => call('usage'),
    members: (vaultId, quiet) => call('members', vaultId, quiet),
    invite: (vaultId, email, role) => call('invite', vaultId, email, role),
    invites: (quiet) => call('invites', quiet),
    acceptInvite: (id) => call('acceptInvite', id),
    declineInvite: (id) => call('declineInvite', id),
    knowsEmail: (email) => call('knowsEmail', email),
    approveInvite: (vaultId, inviteId, email, cmp) => call('approveInvite', vaultId, inviteId, email, cmp),
    fingerprint: (userId) => call('fingerprint', userId),
    setRole: (vaultId, userId, role) => call('setRole', vaultId, userId, role),
    removeMember: (vaultId, userId) => call('removeMember', vaultId, userId),
    transferOwnership: (vaultId, userId) => call('transferOwnership', vaultId, userId),
    leaveVault: (vaultId) => call('leaveVault', vaultId),
    shareItem: (vaultId, itemId, email, role, cmp) => call('shareItem', vaultId, itemId, email, role, cmp),
    sharedItems: () => call('sharedItems'),
    myItemShares: (quiet) => call('myItemShares', quiet),
    revokeItemShare: (shareId) => call('revokeItemShare', shareId),
    markCompared: (userId, keyFp) => call('markCompared', userId, keyFp),
    sendCreate: (vaultId, itemId, expiresSecs, maxViews, password) => call('sendCreate', vaultId, itemId, expiresSecs, maxViews, password),
    sendList: () => call('sendList'),
    sendRevoke: (id) => call('sendRevoke', id),
    sendOpen: (id, keyB64url, password) => call('sendOpen', id, keyB64url, password),
    healthReport: (vaultIds) => call('healthReport', vaultIds),
    breachCheck: (password) => call('breachCheck', password),
    strength: (password) => call('strength', password),
    exportEncrypted: (vaultIds, filePassword) => call('exportEncrypted', vaultIds, filePassword).then(fromB64),
    exportCsv: (vaultIds, confirmToken) => call('exportCsv', vaultIds, confirmToken).then(fromB64),
    emergencyList: () => call('emergencyList'),
    emergencyInvite: (email, waitDays) => call('emergencyInvite', email, waitDays),
    emergencyConfirm: (id, compared, keyFp, repinEmail) => call('emergencyConfirm', id, compared, keyFp, repinEmail),
    emergencySafety: (id) => call('emergencySafety', id),
    emergencyFingerprint: (id) => call('emergencyFingerprint', id),
    emergencyRequest: (id) => call('emergencyRequest', id),
    emergencyDecide: (id, approve) => call('emergencyDecide', id, approve),
    emergencyOpen: (id) => call('emergencyOpen', id),
    travelState: () => call('travelState'),
    travelSet: (on, confirmToken) => call('travelSet', on, confirmToken),
    vaultTravelSafe: (vaultId, safe) => call('vaultTravelSafe', vaultId, safe),
    getSetting: (key) => call('getSetting', key),
    setSetting: (key, value) => call('setSetting', key, value),
    generatePassphrase: (words, separator, capitalize, number) => call('generatePassphrase', words, separator, capitalize, number),
    generatePin: (len) => call('generatePin', len),
    sshKeygen: (comment) => call('sshKeygen', comment),
    sshInspect: (pub, priv) => call('sshInspect', pub, priv),
    importFormats: () => call('importFormats'),
    guessImportFormat: (fileName, firstBytes) => call('guessImportFormat', fileName, toB64(firstBytes)),
    pinValid: (pin) => call('pinValid', pin),
    desktopStatus: () => call('desktopStatus'),
    desktopPairStart: () => call('desktopPairStart'),
    desktopPairConfirm: () => call('desktopPairConfirm'),
    desktopPairCancel: () => call('desktopPairCancel'),
    desktopUnpair: () => call('desktopUnpair'),
    unlockWithDesktop: () => call('unlockWithDesktop'),
  }
  return api
}
