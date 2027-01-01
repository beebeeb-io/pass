// The one adapter between the UI and everything else: the wasm PassSession (through Env), the Beebeeb API and the host's
// storage. Screens call only this module. No chrome.* and no wasm pkg import here: hosts bring both through Env.
// `Pass` delegates every method to an area file; area functions take (core: PassCore, ...args).
import { PassCore } from './core.ts'
import * as auth from './auth.ts'
import * as lockA from './lock.ts'
import * as link from './link.ts'
import * as signup from './signup.ts'
import * as devices from './devices.ts'
import * as vaults from './vaults.ts'
import * as items from './items.ts'
import * as history from './history.ts'
import * as usage from './usage.ts'
import * as attach from './attach.ts'
import * as share from './share.ts'
import * as send from './send.ts'
import * as health from './health.ts'
import * as exportA from './export.ts'
import * as importA from './import.ts'
import * as settings from './settings.ts'
import * as emergency from './emergency.ts'
import * as travel from './travel.ts'
import * as tools from './tools.ts'
import * as trash from './trash.ts'
import * as desktop from './desktop.ts'
import * as pwcopy from './password.ts'
import * as plan from './plan.ts'
import * as snapshotA from './snapshot.ts'
import type { DesktopPairLike, ErasedItem, FillData, GenOptions, ImportResult, LoginMatch, PassApi, SaveDecision, SettingKey, Settings } from './types.ts'

export * from './types.ts'
export * from './plan-state.ts'
export { errMessage } from './core.ts'
export { credFields, loginCreds, decideSave, isKeyEntry, ownFirst, ownVault, startVault } from './items.ts'
export { onVaultChanged } from './live.ts'

/** After an answer of an import: the copy of each item it names that is shared is refreshed for the people it is shared
 *  with. It runs beside the import, one queue slot per step, and is no activity of the person. Best effort: a copy that
 *  could not be refreshed is noted for `missedShares` and tried again by `pushAgain`, never thrown back at the import. */
async function refreshShared(core: PassCore, r: ImportResult | undefined): Promise<void> {
  const pairs = new Map<string, [string, string]>()
  for (const x of Array.isArray(r?.updated_items) ? r.updated_items : []) {
    if (Array.isArray(x) && typeof x[0] === 'string' && typeof x[1] === 'string') pairs.set(`${x[0]}/${x[1]}`, [x[0], x[1]])
  }
  if (!pairs.size) return
  const s = core.session
  let known = false
  try { // one question for the whole import: which of these items are shared
    const shared = new Set((await items.inSlot(() => share.myItemShares(core, true))).map((o) => `${o.vaultId}/${o.itemId}`))
    for (const k of [...pairs.keys()]) if (!shared.has(k)) pairs.delete(k)
    known = true
  } catch { /* not known which are shared: one by one, until one fails too */ }
  for (const [v, i] of pairs.values()) {
    try {
      if (core.session !== s) throw new Error('locked')
      const failed = await items.inSlot(() => share.pushItemShares(core, v, i, true))
      if (failed && !known) return // no answer again: most of the rest is not shared, so it is not noted
    } catch (e) {
      if (!known) return
      share.noteBehind(core, v, i, e) // pushAgain tries it after the next unlock
    }
  }
}

/** Lives in the service worker (extension) or the page (web). The session is the wasm object in memory:
 *  lock, sign-out or worker stop drops it. Nothing secret is written to storage unsealed. */
export class Pass implements PassApi {
  private core: PassCore
  constructor(env: ConstructorParameters<typeof PassCore>[0]) { this.core = new PassCore(env) }
  // Optional on PassApi: instance fields.
  vaultInvites = (vaultId: string, quiet?: boolean) => share.vaultInvites(this.core, vaultId, quiet)
  myItemShares = (quiet?: boolean) => share.myItemShares(this.core, quiet)
  revokeItemShare = (shareId: string) => share.revokeItemShare(this.core, shareId)
  missedShares = () => share.missedShares(this.core)
  markCompared = (userId: string, keyFp: string) => share.markCompared(this.core, userId, keyFp)
  /** Unlock with the handoff the paired desktop app sent (held in the pair object). Worker-side, so no proxy op (instance field). */
  resumeFromDesktop = (pair: DesktopPairLike) => desktop.resumeFromDesktop(this.core, pair)
  revealKeyEntry = (vaultId: string, itemId: string, password: string) => items.revealKeyEntry(this.core, vaultId, itemId, password)
  emergencyAccept = (id: string) => emergency.emergencyAccept(this.core, id)
  emergencyRemove = (id: string) => emergency.emergencyRemove(this.core, id)

  /** The lock event: `cb` runs every time the session is dropped, whatever caused it. Host-side only (no proxy op). */
  onLock = (cb: () => void): void => this.core.onLock(cb)

  /** Every touch (host-side only, no proxy op): the extension worker refreshes its session-resume record from it. */
  onTouch = (cb: () => void): void => this.core.onTouch(cb)
  /** Session resume (host-side only): seal the unlocked session / unlock from a stored record. */
  exportResume = () => lockA.exportResume(this.core)
  resumeFrom = (rec: { r: string; blob: string }) => lockA.resumeSession(this.core, rec)
  resumeRemove = () => lockA.resumeRemoveShare(this.core)

  /** Call on user activity: pushes the auto-lock out. */
  touch() { this.core.touch() }
  state(...a: Parameters<PassApi['state']>): ReturnType<PassApi['state']> { return auth.state(this.core, ...a) }
  plan(...a: Parameters<PassApi['plan']>): ReturnType<PassApi['plan']> { return plan.planNow(this.core, ...a) }
  hasCopy(...a: Parameters<PassApi['hasCopy']>): ReturnType<PassApi['hasCopy']> { return snapshotA.hasCopy(this.core, ...a) }
  openCopy(...a: Parameters<PassApi['openCopy']>): ReturnType<PassApi['openCopy']> { return snapshotA.openCopy(this.core, ...a) }
  openExport(...a: Parameters<PassApi['openExport']>): ReturnType<PassApi['openExport']> { return exportA.openExport(this.core, ...a) }
  exportMissing(...a: Parameters<PassApi['exportMissing']>): ReturnType<PassApi['exportMissing']> { return exportA.exportMissing(this.core, ...a) }
  lockInfo(...a: Parameters<PassApi['lockInfo']>): ReturnType<PassApi['lockInfo']> { return lockA.lockInfo(this.core, ...a) }
  email(...a: Parameters<PassApi['email']>): ReturnType<PassApi['email']> { return auth.email(this.core, ...a) }
  signIn(...a: Parameters<PassApi['signIn']>): ReturnType<PassApi['signIn']> { return auth.signIn(this.core, ...a) }
  verifySecondFactor(...a: Parameters<PassApi['verifySecondFactor']>): ReturnType<PassApi['verifySecondFactor']> { return auth.verifySecondFactor(this.core, ...a) }
  needsPhrase(...a: Parameters<PassApi['needsPhrase']>): ReturnType<PassApi['needsPhrase']> { return auth.needsPhrase(this.core, ...a) }
  unlockWithPhrase(...a: Parameters<PassApi['unlockWithPhrase']>): ReturnType<PassApi['unlockWithPhrase']> { return auth.unlockWithPhrase(this.core, ...a) }
  unlock(...a: Parameters<PassApi['unlock']>): ReturnType<PassApi['unlock']> { return lockA.unlock(this.core, ...a) }
  lock(...a: Parameters<PassApi['lock']>): ReturnType<PassApi['lock']> { return auth.lock(this.core, ...a) }
  signOut(...a: Parameters<PassApi['signOut']>): ReturnType<PassApi['signOut']> { return auth.signOut(this.core, ...a) }
  vaults(...a: Parameters<PassApi['vaults']>): ReturnType<PassApi['vaults']> { return vaults.vaults(this.core, ...a) }
  async items(...a: Parameters<PassApi['items']>): ReturnType<PassApi['items']> {
    const rows = await items.items(this.core, ...a)
    share.pushAgain(this.core, a[0])
    return rows
  }
  unread(...a: Parameters<NonNullable<PassApi['unread']>>): ReturnType<NonNullable<PassApi['unread']>> { return items.unread(this.core, ...a) }
  totp(...a: Parameters<PassApi['totp']>): ReturnType<PassApi['totp']> { return items.totp(this.core, ...a) }
  async saveItem(...a: Parameters<PassApi['saveItem']>): ReturnType<PassApi['saveItem']> {
    const rev = await items.saveItem(this.core, ...a)
    await share.pushItemShares(this.core, a[0], a[1])
    return rev
  }
  async addSiteTo(pageUrl: string, vaultId: string, itemId: string): Promise<void> {
    await items.addSiteTo(this.core, pageUrl, vaultId, itemId)
    await share.pushItemShares(this.core, vaultId, itemId)
  }
  async updatePassword(pageUrl: string, vaultId: string, itemId: string, password: string): Promise<void> {
    await items.updatePassword(this.core, pageUrl, vaultId, itemId, password)
    await share.pushItemShares(this.core, vaultId, itemId)
  }
  async restoreRevision(...a: Parameters<PassApi['restoreRevision']>): ReturnType<PassApi['restoreRevision']> {
    const rev = await history.restoreRevision(this.core, ...a)
    await share.pushItemShares(this.core, a[0], a[1])
    return rev
  }
  rebaseItem(...a: Parameters<PassApi['rebaseItem']>): ReturnType<PassApi['rebaseItem']> { return items.rebaseItem(this.core, ...a) }
  createItem(...a: Parameters<PassApi['createItem']>): ReturnType<PassApi['createItem']> { return items.createItem(this.core, ...a) }
  deleteItem(...a: Parameters<PassApi['deleteItem']>): ReturnType<PassApi['deleteItem']> { return items.deleteItem(this.core, ...a) }
  generate(...a: Parameters<PassApi['generate']>): ReturnType<PassApi['generate']> { return items.generate(this.core, ...a) }
  entropy(...a: Parameters<PassApi['entropy']>): ReturnType<PassApi['entropy']> { return items.entropy(this.core, ...a) }
  importPreview(...a: Parameters<PassApi['importPreview']>): ReturnType<PassApi['importPreview']> { return importA.importPreview(this.core, ...a) }
  async importCommit(...a: Parameters<PassApi['importCommit']>): ReturnType<PassApi['importCommit']> {
    const r = await importA.importCommit(this.core, ...a)
    void refreshShared(this.core, r).catch(() => undefined)
    return r
  }
  async importContinue(...a: Parameters<PassApi['importContinue']>): ReturnType<PassApi['importContinue']> {
    const r = await importA.importContinue(this.core, ...a)
    void refreshShared(this.core, r).catch(() => undefined)
    return r
  }
  async importCancel(...a: Parameters<PassApi['importCancel']>): ReturnType<PassApi['importCancel']> {
    const r = await importA.importCancel(this.core, ...a)
    void refreshShared(this.core, r).catch(() => undefined)
    return r
  }
  autoLockMinutes(...a: Parameters<PassApi['autoLockMinutes']>): ReturnType<PassApi['autoLockMinutes']> { return settings.autoLockMinutes(this.core, ...a) }
  setAutoLockMinutes(...a: Parameters<PassApi['setAutoLockMinutes']>): ReturnType<PassApi['setAutoLockMinutes']> { return settings.setAutoLockMinutes(this.core, ...a) }
  neverOfferList(...a: Parameters<PassApi['neverOfferList']>): ReturnType<PassApi['neverOfferList']> { return settings.neverOfferList(this.core, ...a) }
  setNeverOffer(...a: Parameters<PassApi['setNeverOffer']>): ReturnType<PassApi['setNeverOffer']> { return settings.setNeverOffer(this.core, ...a) }
  createVault(...a: Parameters<PassApi['createVault']>): ReturnType<PassApi['createVault']> { return vaults.createVault(this.core, ...a) }
  renameVault(...a: Parameters<PassApi['renameVault']>): ReturnType<PassApi['renameVault']> { return vaults.renameVault(this.core, ...a) }
  forgetDevice(...a: Parameters<PassApi['forgetDevice']>): ReturnType<PassApi['forgetDevice']> { return auth.forgetDevice(this.core, ...a) }
  staleKey(...a: Parameters<PassApi['staleKey']>): ReturnType<PassApi['staleKey']> { return auth.staleKey(this.core, ...a) }
  setPin(...a: Parameters<PassApi['setPin']>): ReturnType<PassApi['setPin']> { return lockA.setPin(this.core, ...a) }
  removePin(...a: Parameters<PassApi['removePin']>): ReturnType<PassApi['removePin']> { return lockA.removePin(this.core, ...a) }
  unlockWithPin(...a: Parameters<PassApi['unlockWithPin']>): ReturnType<PassApi['unlockWithPin']> { return lockA.unlockWithPin(this.core, ...a) }
  passkeyEnrollBegin(...a: Parameters<PassApi['passkeyEnrollBegin']>): ReturnType<PassApi['passkeyEnrollBegin']> { return lockA.passkeyEnrollBegin(this.core, ...a) }
  passkeyEnrollFinish(...a: Parameters<PassApi['passkeyEnrollFinish']>): ReturnType<PassApi['passkeyEnrollFinish']> { return lockA.passkeyEnrollFinish(this.core, ...a) }
  passkeyUnlockBegin(...a: Parameters<PassApi['passkeyUnlockBegin']>): ReturnType<PassApi['passkeyUnlockBegin']> { return lockA.passkeyUnlockBegin(this.core, ...a) }
  passkeyUnlockFinish(...a: Parameters<PassApi['passkeyUnlockFinish']>): ReturnType<PassApi['passkeyUnlockFinish']> { return lockA.passkeyUnlockFinish(this.core, ...a) }
  enrollPasskey(...a: Parameters<PassApi['enrollPasskey']>): ReturnType<PassApi['enrollPasskey']> { return lockA.enrollPasskey(this.core, ...a) }
  removePasskey(...a: Parameters<PassApi['removePasskey']>): ReturnType<PassApi['removePasskey']> { return lockA.removePasskey(this.core, ...a) }
  unlockWithPasskey(...a: Parameters<PassApi['unlockWithPasskey']>): ReturnType<PassApi['unlockWithPasskey']> { return lockA.unlockWithPasskey(this.core, ...a) }
  online(...a: Parameters<PassApi['online']>): ReturnType<PassApi['online']> { return lockA.online(this.core, ...a) }
  lastSynced(...a: Parameters<PassApi['lastSynced']>): ReturnType<PassApi['lastSynced']> { return lockA.lastSynced(this.core, ...a) }
  linkStart(...a: Parameters<PassApi['linkStart']>): ReturnType<PassApi['linkStart']> { return link.linkStart(this.core, ...a) }
  linkPoll(...a: Parameters<PassApi['linkPoll']>): ReturnType<PassApi['linkPoll']> { return link.linkPoll(this.core, ...a) }
  linkFinish(...a: Parameters<PassApi['linkFinish']>): ReturnType<PassApi['linkFinish']> { return link.linkFinish(this.core, ...a) }
  linkPending(...a: Parameters<PassApi['linkPending']>): ReturnType<PassApi['linkPending']> { return link.linkPending(this.core, ...a) }
  linkApprove(...a: Parameters<PassApi['linkApprove']>): ReturnType<PassApi['linkApprove']> { return link.linkApprove(this.core, ...a) }
  linkDeny(...a: Parameters<PassApi['linkDeny']>): ReturnType<PassApi['linkDeny']> { return link.linkDeny(this.core, ...a) }
  linkCancel(linkId: string): void { link.linkCancel(this.core, linkId) }
  linkStartAnon(...a: Parameters<PassApi['linkStartAnon']>): ReturnType<PassApi['linkStartAnon']> { return link.linkStartAnon(this.core, ...a) }
  linkShortCode(...a: Parameters<PassApi['linkShortCode']>): ReturnType<PassApi['linkShortCode']> { return link.linkShortCode(this.core, ...a) }
  linkFinishDevice(...a: Parameters<PassApi['linkFinishDevice']>): ReturnType<PassApi['linkFinishDevice']> { return link.linkFinishDevice(this.core, ...a) }
  linkClaim(...a: Parameters<PassApi['linkClaim']>): ReturnType<PassApi['linkClaim']> { return link.linkClaim(this.core, ...a) }
  linkAnonReview(...a: Parameters<PassApi['linkAnonReview']>): ReturnType<PassApi['linkAnonReview']> { return link.linkAnonReview(this.core, ...a) }
  signUpStart(...a: Parameters<PassApi['signUpStart']>): ReturnType<PassApi['signUpStart']> { return signup.signUpStart(this.core, ...a) }
  signUpVerifyEmail(...a: Parameters<PassApi['signUpVerifyEmail']>): ReturnType<PassApi['signUpVerifyEmail']> { return signup.signUpVerifyEmail(this.core, ...a) }
  signUpAcceptTerms(...a: Parameters<PassApi['signUpAcceptTerms']>): ReturnType<PassApi['signUpAcceptTerms']> { return signup.signUpAcceptTerms(this.core, ...a) }
  signUpSetPassword(...a: Parameters<PassApi['signUpSetPassword']>): ReturnType<PassApi['signUpSetPassword']> { return signup.signUpSetPassword(this.core, ...a) }
  signUpMinLength(): number { return signup.signUpMinLength(this.core) }
  signUpPhrase(...a: Parameters<PassApi['signUpPhrase']>): ReturnType<PassApi['signUpPhrase']> { return signup.signUpPhrase(this.core, ...a) }
  signUpAcknowledgeSaved(...a: Parameters<PassApi['signUpAcknowledgeSaved']>): ReturnType<PassApi['signUpAcknowledgeSaved']> { return signup.signUpAcknowledgeSaved(this.core, ...a) }
  signUpFinish(...a: Parameters<PassApi['signUpFinish']>): ReturnType<PassApi['signUpFinish']> { return signup.signUpFinish(this.core, ...a) }
  recoverStart(...a: Parameters<PassApi['recoverStart']>): ReturnType<PassApi['recoverStart']> { return signup.recoverStart(this.core, ...a) }
  recoverFinish(...a: Parameters<PassApi['recoverFinish']>): ReturnType<PassApi['recoverFinish']> { return signup.recoverFinish(this.core, ...a) }
  changePassword = (current: string, next: string, signOutOthers: boolean) => pwcopy.changePassword(this.core, current, next, signOutOthers)
  deviceError(): string | undefined { return this.core.deviceError }
  stepUp(...a: Parameters<PassApi['stepUp']>): ReturnType<PassApi['stepUp']> { return devices.stepUp(this.core, ...a) }
  deleteAccount(...a: Parameters<PassApi['deleteAccount']>): ReturnType<PassApi['deleteAccount']> { return devices.deleteAccount(this.core, ...a) }
  sessions(...a: Parameters<PassApi['sessions']>): ReturnType<PassApi['sessions']> { return devices.sessions(this.core, ...a) }
  revokeSession(...a: Parameters<PassApi['revokeSession']>): ReturnType<PassApi['revokeSession']> { return devices.revokeSession(this.core, ...a) }
  revokeOthers(...a: Parameters<PassApi['revokeOthers']>): ReturnType<PassApi['revokeOthers']> { return devices.revokeOthers(this.core, ...a) }
  devices(...a: Parameters<PassApi['devices']>): ReturnType<PassApi['devices']> { return devices.devices(this.core, ...a) }
  activity(...a: Parameters<PassApi['activity']>): ReturnType<PassApi['activity']> { return devices.activity(this.core, ...a) }
  updateVault(...a: Parameters<PassApi['updateVault']>): ReturnType<PassApi['updateVault']> { return vaults.updateVault(this.core, ...a) }
  deleteVault(...a: Parameters<PassApi['deleteVault']>): ReturnType<PassApi['deleteVault']> { return vaults.deleteVault(this.core, ...a) }
  moveItem(...a: Parameters<PassApi['moveItem']>): ReturnType<PassApi['moveItem']> { return vaults.moveItem(this.core, ...a) }
  emptyOldTrash(keep: string[]): Promise<ErasedItem[]> { return trash.emptyOldTrash(this.core, keep) }
  recordUse(...a: Parameters<PassApi['recordUse']>): ReturnType<PassApi['recordUse']> { return usage.recordUse(this.core, ...a) }
  lastUsed(...a: Parameters<PassApi['lastUsed']>): ReturnType<PassApi['lastUsed']> { return usage.lastUsed(this.core, ...a) }
  itemHistory(...a: Parameters<PassApi['itemHistory']>): ReturnType<PassApi['itemHistory']> { return history.itemHistory(this.core, ...a) }
  attachUpload(...a: Parameters<PassApi['attachUpload']>): ReturnType<PassApi['attachUpload']> { return attach.attachUpload(this.core, ...a) }
  attachDownload(...a: Parameters<PassApi['attachDownload']>): ReturnType<PassApi['attachDownload']> { return attach.attachDownload(this.core, ...a) }
  attachDelete(...a: Parameters<PassApi['attachDelete']>): ReturnType<PassApi['attachDelete']> { return attach.attachDelete(this.core, ...a) }
  usage(...a: Parameters<PassApi['usage']>): ReturnType<PassApi['usage']> { return attach.usage(this.core, ...a) }
  members(...a: Parameters<PassApi['members']>): ReturnType<PassApi['members']> { return share.members(this.core, ...a) }
  invite(...a: Parameters<PassApi['invite']>): ReturnType<PassApi['invite']> { return share.invite(this.core, ...a) }
  invites(...a: Parameters<PassApi['invites']>): ReturnType<PassApi['invites']> { return share.invites(this.core, ...a) }
  acceptInvite(...a: Parameters<PassApi['acceptInvite']>): ReturnType<PassApi['acceptInvite']> { return share.acceptInvite(this.core, ...a) }
  declineInvite(id: string): Promise<void> { return share.declineInvite(this.core, id) }
  knowsEmail(email: string): Promise<boolean> { return share.knowsEmail(this.core, email) }
  approveInvite(...a: Parameters<PassApi['approveInvite']>): ReturnType<PassApi['approveInvite']> { return share.approveInvite(this.core, ...a) }
  fingerprint(...a: Parameters<PassApi['fingerprint']>): ReturnType<PassApi['fingerprint']> { return share.fingerprint(this.core, ...a) }
  setRole(...a: Parameters<PassApi['setRole']>): ReturnType<PassApi['setRole']> { return share.setRole(this.core, ...a) }
  removeMember(...a: Parameters<PassApi['removeMember']>): ReturnType<PassApi['removeMember']> { return share.removeMember(this.core, ...a) }
  transferOwnership(...a: Parameters<PassApi['transferOwnership']>): ReturnType<PassApi['transferOwnership']> { return share.transferOwnership(this.core, ...a) }
  leaveVault(...a: Parameters<PassApi['leaveVault']>): ReturnType<PassApi['leaveVault']> { return share.leaveVault(this.core, ...a) }
  shareItem(...a: Parameters<PassApi['shareItem']>): ReturnType<PassApi['shareItem']> { return share.shareItem(this.core, ...a) }
  sharedItems(...a: Parameters<PassApi['sharedItems']>): ReturnType<PassApi['sharedItems']> { return share.sharedItems(this.core, ...a) }
  sendCreate(...a: Parameters<PassApi['sendCreate']>): ReturnType<PassApi['sendCreate']> { return send.sendCreate(this.core, ...a) }
  sendList(...a: Parameters<PassApi['sendList']>): ReturnType<PassApi['sendList']> { return send.sendList(this.core, ...a) }
  sendRevoke(...a: Parameters<PassApi['sendRevoke']>): ReturnType<PassApi['sendRevoke']> { return send.sendRevoke(this.core, ...a) }
  healthReport(...a: Parameters<PassApi['healthReport']>): ReturnType<PassApi['healthReport']> { return health.healthReport(this.core, ...a) }
  healthLocal(...a: Parameters<PassApi['healthLocal']>): ReturnType<PassApi['healthLocal']> { return health.healthLocal(this.core, ...a) }
  breachCheck(...a: Parameters<PassApi['breachCheck']>): ReturnType<PassApi['breachCheck']> { return health.breachCheck(this.core, ...a) }
  exportEncrypted(...a: Parameters<PassApi['exportEncrypted']>): ReturnType<PassApi['exportEncrypted']> { return exportA.exportEncrypted(this.core, ...a) }
  exportCsv(...a: Parameters<PassApi['exportCsv']>): ReturnType<PassApi['exportCsv']> { return exportA.exportCsv(this.core, ...a) }
  emergencyList(...a: Parameters<PassApi['emergencyList']>): ReturnType<PassApi['emergencyList']> { return emergency.emergencyList(this.core, ...a) }
  emergencyInvite(...a: Parameters<PassApi['emergencyInvite']>): ReturnType<PassApi['emergencyInvite']> { return emergency.emergencyInvite(this.core, ...a) }
  emergencyFingerprint(...a: Parameters<PassApi['emergencyFingerprint']>): ReturnType<PassApi['emergencyFingerprint']> { return emergency.emergencyFingerprint(this.core, ...a) }
  emergencySafety(...a: Parameters<PassApi['emergencySafety']>): ReturnType<PassApi['emergencySafety']> { return emergency.emergencySafety(this.core, ...a) }
  emergencyConfirm(...a: Parameters<PassApi['emergencyConfirm']>): ReturnType<PassApi['emergencyConfirm']> { return emergency.emergencyConfirm(this.core, ...a) }
  emergencyCodes(...a: Parameters<PassApi['emergencyCodes']>): ReturnType<PassApi['emergencyCodes']> { return emergency.emergencyCodes(this.core, ...a) }
  emergencyRequest(...a: Parameters<PassApi['emergencyRequest']>): ReturnType<PassApi['emergencyRequest']> { return emergency.emergencyRequest(this.core, ...a) }
  emergencyDecide(...a: Parameters<PassApi['emergencyDecide']>): ReturnType<PassApi['emergencyDecide']> { return emergency.emergencyDecide(this.core, ...a) }
  emergencyOpen(...a: Parameters<PassApi['emergencyOpen']>): ReturnType<PassApi['emergencyOpen']> { return emergency.emergencyOpen(this.core, ...a) }
  travelState(...a: Parameters<PassApi['travelState']>): ReturnType<PassApi['travelState']> { return travel.travelState(this.core, ...a) }
  travelSet(...a: Parameters<PassApi['travelSet']>): ReturnType<PassApi['travelSet']> { return travel.travelSet(this.core, ...a) }
  vaultTravelSafe(...a: Parameters<PassApi['vaultTravelSafe']>): ReturnType<PassApi['vaultTravelSafe']> { return travel.vaultTravelSafe(this.core, ...a) }
  generatePassphrase(...a: Parameters<PassApi['generatePassphrase']>): ReturnType<PassApi['generatePassphrase']> { return tools.generatePassphrase(this.core, ...a) }
  generatePin(...a: Parameters<PassApi['generatePin']>): ReturnType<PassApi['generatePin']> { return tools.generatePin(this.core, ...a) }
  sshInspect(...a: Parameters<PassApi['sshInspect']>): ReturnType<PassApi['sshInspect']> { return tools.sshInspect(this.core, ...a) }
  sshKeygen(...a: Parameters<PassApi['sshKeygen']>): ReturnType<PassApi['sshKeygen']> { return tools.sshKeygen(this.core, ...a) }
  importFormats(...a: Parameters<PassApi['importFormats']>): ReturnType<PassApi['importFormats']> { return importA.importFormats(this.core, ...a) }
  importSources(...a: Parameters<PassApi['importSources']>): ReturnType<PassApi['importSources']> { return importA.importSources(this.core, ...a) }
  guessImportFormat(...a: Parameters<PassApi['guessImportFormat']>): ReturnType<PassApi['guessImportFormat']> { return importA.guessImportFormat(this.core, ...a) }
  pinValid(...a: Parameters<PassApi['pinValid']>): ReturnType<PassApi['pinValid']> { return tools.pinValid(this.core, ...a) }
  sendOpen(...a: Parameters<PassApi['sendOpen']>): ReturnType<PassApi['sendOpen']> { return send.sendOpen(this.core, ...a) }
  strength(...a: Parameters<PassApi['strength']>): ReturnType<PassApi['strength']> { return health.strength(this.core, ...a) }
  getSetting<K extends SettingKey>(key: K): Promise<Settings[K]> { return settings.getSetting(this.core, key) }
  setSetting<K extends SettingKey>(key: K, value: Settings[K]): Promise<void> { return settings.setSetting(this.core, key, value) }

  // ---- browser fill / save (used by the background worker for the content script) ----
  matches(pageUrl: string, otp = false): Promise<LoginMatch[]> { return items.matches(this.core, pageUrl, otp) }
  allLogins(): Promise<LoginMatch[]> { return items.allLogins(this.core) }
  findLogin(vaultId: string, itemId: string): Promise<LoginMatch | undefined> { return items.findLogin(this.core, vaultId, itemId) }
  fillData(vaultId: string, itemId: string, pageUrl: string): Promise<FillData> { return items.fillData(this.core, vaultId, itemId, pageUrl) }
  saveDecision(pageUrl: string, username: string, password: string): Promise<SaveDecision> { return items.saveDecision(this.core, pageUrl, username, password) }
  saveLogin(pageUrl: string, username: string, password: string): Promise<void> { return items.saveLogin(this.core, pageUrl, username, password) }
  copy(text: string): Promise<void> { return items.copy(this.core, text) }
}
