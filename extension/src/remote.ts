// Popup-side proxy for the service worker's Pass: same API, every call is a message.
import type { ImportFormat, PassApi } from '../../ui/src/pass.ts'
import { PARTS_GONE, PART_BYTES } from './messages.ts'
import type { PartRef, PopupMsg, PopupReply } from './messages.ts'
import { b64Into, bytesToB64 } from './parts.ts'
import { enrollPasskeyFlow, unlockPasskeyFlow } from '../../ui/src/pass/passkey-flow.ts'
import { browserWebauthn } from '../../ui/src/pass/webauthn.ts'
import type { Webauthn } from '../../ui/src/pass/types.ts'

const toB64 = (d: Uint8Array | string): string => (typeof d === 'string' ? d : bytesToB64(d))

function fromB64(v: unknown): Uint8Array {
  if (v instanceof Uint8Array) return v
  if (typeof v !== 'string') throw new Error('expected base64 bytes')
  return Uint8Array.from(atob(v), (c) => c.charCodeAt(0))
}

const DOWNLOAD_STOPPED = 'The download stopped halfway. Try again.'
const UPLOAD_STOPPED = 'The upload stopped halfway. Try again.'
/** The worker gave no answer or lost the file on the way. The code tells a screen that nothing was wrong with what was sent. */
const unreachable = (message: string): Error => Object.assign(new Error(message), { code: 'unreachable' })
/** A part is answered at once; only a worker busy with one long calculation, or a stopped one, makes it wait. */
const PART_WAIT_MS = 60_000
async function part(op: 'partStart' | 'partPut' | 'partTake', ...args: unknown[]): Promise<unknown> {
  let timer: ReturnType<typeof setTimeout> | undefined
  try {
    const r = (await Promise.race([
      chrome.runtime.sendMessage({ t: 'popup', op, args } satisfies PopupMsg),
      new Promise<undefined>((res) => { timer = setTimeout(() => res(undefined), PART_WAIT_MS) }),
    ])) as PopupReply | undefined
    if (!r?.ok) throw new Error(r?.error ?? PARTS_GONE)
    return r.value
  } finally { clearTimeout(timer) }
}
const dropPart = (id: string) => void Promise.resolve(chrome.runtime.sendMessage({ t: 'popup', op: 'partDrop', args: [id] } satisfies PopupMsg)).catch(() => undefined)

async function takeParts(p: { id: string; size: number }): Promise<Uint8Array> {
  let out: Uint8Array | undefined
  try {
    out = new Uint8Array(p.size)
    for (let at = 0; at < p.size;) {
      const n = b64Into(String(await part('partTake', p.id, at)), out, at)
      if (!n) throw new Error(PARTS_GONE)
      at += n
    }
    return out
  } catch {
    out?.fill(0)
    dropPart(p.id)
    throw new Error(DOWNLOAD_STOPPED)
  }
}
/** File bytes for a call: small ones travel in it, big ones go ahead in parts and the call names them. */
async function fileArg(d: Uint8Array | string): Promise<string | PartRef> {
  if (typeof d === 'string' || d.length <= PART_BYTES) return toB64(d)
  let id: string | undefined
  try {
    id = String(await part('partStart', d.length))
    for (let at = 0; at < d.length; at += PART_BYTES) await part('partPut', id, at, bytesToB64(d.subarray(at, at + PART_BYTES)))
    return { part: id }
  } catch {
    if (id) dropPart(id)
    throw unreachable(UPLOAD_STOPPED)
  }
}

/** Fire-and-forget "the popup / vault tab was left": the worker locks when the auto-lock setting is Immediately. */
export const leaveSignal = (): Promise<unknown> => chrome.runtime.sendMessage({ t: 'popup', op: 'leave', args: [] } satisfies PopupMsg)

/** Right after a browser start (or an update of the worker) nobody listens yet: the message was not delivered, so any call may be sent again. */
const NOT_THERE = /receiving end does not exist|could not establish connection/i
const WAKE_MS = 10_000
const WAKE_STEP_MS = 250
/** Sends a message; while the worker is waking it asks again, for 10 seconds at most. */
async function deliver(m: PopupMsg): Promise<PopupReply | undefined> {
  const until = Date.now() + WAKE_MS
  for (;;) {
    try { return await chrome.runtime.sendMessage(m) } catch (e) {
      if (!NOT_THERE.test((e as Error)?.message ?? '') || Date.now() >= until) return undefined // stopped halfway, or the extension was updated
      await new Promise((ok) => setTimeout(ok, WAKE_STEP_MS))
    }
  }
}

/** `wa` is injectable for tests; the real one is navigator.credentials, which only a page (the vault tab) has. */
export function remotePass(wa: Webauthn = browserWebauthn): PassApi {
  const call = async (op: PopupMsg['op'], ...args: unknown[]) => {
    const r = await deliver({ t: 'popup', op, args })
    if (!r) throw unreachable('Beebeeb Pass is not responding')
    if (!r.ok && r.error === PARTS_GONE) throw unreachable(UPLOAD_STOPPED)
    if (!r.ok) throw Object.assign(new Error(r.error),
      typeof r.attemptsLeft === 'number' ? { attemptsLeft: r.attemptsLeft } : {}, typeof r.code === 'string' ? { code: r.code } : {})
    return (r.parts ? await takeParts(r.parts) : r.value) as any
  }
  const api: PassApi = {
    pickTarget: () => call('pickTarget'),
    fillPick: (v, i, h) => call('fillPick', v, i, h),
    state: () => call('state'),
    plan: (ask) => call('plan', ...(ask === undefined ? [] : [ask])),
    hasCopy: () => call('hasCopy'),
    openCopy: () => call('openCopy'),
    openExport: (confirmToken) => call('openExport', confirmToken),
    exportMissing: () => call('exportMissing'),
    missedShares: () => call('missedShares'),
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
    unread: (v) => call('unread', v),
    totp: (s) => call('totp', s),
    recordUse: (v, i, k, at) => call('recordUse', v, i, k, at).catch(() => undefined),
    lastUsed: (v) => call('lastUsed', v).catch(() => ({})),
    saveItem: (v, i, it, r, b) => call('saveItem', v, i, it, r, b),
    rebaseItem: (d, b, l) => call('rebaseItem', d, b, l),
    createItem: (v, it) => call('createItem', v, it),
    deleteItem: (v, i, r) => call('deleteItem', v, i, r),
    generate: (o) => call('generate', o),
    entropy: (o) => call('entropy', o),
    // The file password (KeePass, a Beebeeb export) goes along when there is one.
    importPreview: async (f: ImportFormat, d: Uint8Array | string, password?: string) => call('importPreview', f, await fileArg(d), ...(password ? [password] : [])),
    importCommit: async (v: string, f: ImportFormat, d: Uint8Array | string, password?: string) => call('importCommit', v, f, await fileArg(d), ...(password ? [password] : [])),
    importContinue: (job) => call('importContinue', job),
    importCancel: (job) => call('importCancel', job),
    autoLockMinutes: () => call('autoLockMinutes'),
    setAutoLockMinutes: (m) => call('setAutoLockMinutes', m),
    neverOfferList: () => call('neverOfferList'),
    setNeverOffer: (h, on) => call('setNeverOffer', h, on),
    createVault: (n, look) => call('createVault', n, look),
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
    signUpAcknowledgeSaved: () => call('signUpAcknowledgeSaved'),
    signUpFinish: (deviceName) => call('signUpFinish', deviceName),
    recoverStart: (email, phrase) => call('recoverStart', email, phrase),
    recoverFinish: (newPassword) => call('recoverFinish', newPassword),
    stepUp: (password) => call('stepUp', password),
    changePassword: (current, next, signOutOthers) => call('changePassword', current, next, signOutOthers),
    deviceError: () => call('deviceError'),
    // A message has no undefined: null keeps the place of a code that is not there.
    deleteAccount: (confirmToken, code, storeRenewalKnown) => call('deleteAccount', confirmToken, ...(storeRenewalKnown ? [code || null, true] : code ? [code] : [])),
    sessions: () => call('sessions'),
    revokeSession: (id) => call('revokeSession', id),
    revokeOthers: () => call('revokeOthers'),
    devices: () => call('devices'),
    activity: (cursor) => call('activity', cursor),
    updateVault: (vaultId, meta, baseRevision) => call('updateVault', vaultId, meta, baseRevision),
    deleteVault: (vaultId, baseRevision) => call('deleteVault', vaultId, baseRevision),
    moveItem: (fromVaultId, toVaultId, itemId) => call('moveItem', fromVaultId, toVaultId, itemId),
    emptyOldTrash: (keep) => call('emptyOldTrash', keep),
    itemHistory: (vaultId, itemId) => call('itemHistory', vaultId, itemId),
    restoreRevision: (vaultId, itemId, revision) => call('restoreRevision', vaultId, itemId, revision),
    attachUpload: async (vaultId, itemId, name, mime, data) => call('attachUpload', vaultId, itemId, name, mime, await fileArg(data)),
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
    sharedItems: (quiet) => call('sharedItems', ...(quiet ? [true] : [])),
    vaultInvites: (vaultId, quiet) => call('vaultInvites', vaultId, quiet),
    myItemShares: (quiet) => call('myItemShares', quiet),
    revokeItemShare: (shareId) => call('revokeItemShare', shareId),
    markCompared: (userId, keyFp) => call('markCompared', userId, keyFp),
    sendCreate: (vaultId, itemId, expiresSecs, maxViews, password) => call('sendCreate', vaultId, itemId, expiresSecs, maxViews, password),
    sendList: () => call('sendList'),
    sendRevoke: (id) => call('sendRevoke', id),
    sendOpen: (id, keyB64url, password) => call('sendOpen', id, keyB64url, password),
    healthReport: (vaultIds, again) => call('healthReport', vaultIds, ...(again ? [true] : [])),
    healthLocal: (vaultIds) => call('healthLocal', vaultIds),
    breachCheck: (password) => call('breachCheck', password),
    strength: (password) => call('strength', password),
    exportEncrypted: (vaultIds, filePassword, accountPassword) => call('exportEncrypted', vaultIds, filePassword, ...(accountPassword === undefined ? [] : [accountPassword])).then(fromB64),
    // Never cached anywhere (worker-cache.ts holds list reads only); the worker takes it from extension pages alone.
    revealKeyEntry: (vaultId, itemId, password) => call('revealKeyEntry', vaultId, itemId, password),
    exportCsv: (vaultIds, confirmToken) => call('exportCsv', vaultIds, confirmToken).then(fromB64),
    emergencyList: (quiet) => call('emergencyList', ...(quiet ? [true] : [])),
    emergencyInvite: (email, waitDays) => call('emergencyInvite', email, waitDays),
    emergencyAccept: (id) => call('emergencyAccept', id),
    emergencyConfirm: (id, compared, keyFp, repinEmail) => call('emergencyConfirm', id, compared, keyFp, repinEmail),
    emergencyCodes: (id, allow) => call('emergencyCodes', id, allow),
    emergencySafety: (id) => call('emergencySafety', id),
    emergencyFingerprint: (id) => call('emergencyFingerprint', id),
    emergencyRequest: (id) => call('emergencyRequest', id),
    emergencyDecide: (id, approve) => call('emergencyDecide', id, approve),
    emergencyRemove: (id) => call('emergencyRemove', id),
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
    importSources: () => call('importSources'),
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
