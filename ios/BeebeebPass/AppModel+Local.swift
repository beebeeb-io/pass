import BeebeebWide
import Foundation
import LocalAuthentication
import Security
import SwiftUI
import UIKit

/// Offline create steps (PI-K10..K14): 1 Master key (words and the saved tick), 2 Password, 3 Face ID, 4 AutoFill, 5 Backup, 6 Import.
enum LocalStep: Int, Equatable { case master = 1, password, faceId, autofill, backup, importFiles }

// MARK: offline vault (po-i2): create, unlock, recover

/// The Face ID credential name inside the local vault file.
private let localFaceCredential = "face-id"

enum LocalLockAlert: Equatable { case faceFailed, faceCancelled, wrongPassword, wrongWords }

extension AppModel {
    private var nowMs: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

    /// "Use offline": the master key (12 words) is made first and kept in this one object; nothing is stored yet.
    func startLocalSetup() {
        error = nil; wrongWords = false
        do {
            let c = try LocalCreate.begin()
            localCreate = c
            localWords = try c.words().split(separator: " ").map(String.init)
            localChallenge = []
            stage = .localSetup(.master)
        } catch { self.error = Self.message(error) }
    }

    /// Back on step 1: nothing was written, drop the LocalCreate.
    func cancelLocalSetup() {
        localCreate = nil; localWords = []; localChallenge = []; wrongWords = false; error = nil
        stage = .signedOut
    }

    func localSetupBack(to step: LocalStep) { error = nil; wrongWords = false; stage = .localSetup(step) }

    /// PI-K10 Continue: the "I have saved my master key" tick, no re-typing. Core opens `finish` on it.
    func localMasterSaved() {
        guard let c = localCreate else { return }
        do {
            try c.acknowledgeSaved()
            wrongWords = false; error = nil
            stage = .localSetup(.password)
        } catch { self.error = Self.message(error) }
    }

    /// Said when a new vault could not be written: core kept nothing on the disk and the same 12 words.
    nonisolated static var localSetupFailedCopy: String {
        String(localized: "Pass couldn't save your vault. Check that this \(BBDevice.word) has free space, then tap Continue again. Your master key stays the same.")
    }
    nonisolated static var localVaultExistsCopy: String {
        String(localized: "This \(BBDevice.word) already has an offline vault.")
    }

    /// PI-K12 Continue: writes the vault set with "Personal" and opens the session. A failed write stays on this step.
    func localFinish(password pw: String) async {
        guard let c = localCreate else { return }
        let f = fetch, now = nowMs
        let made: Result<PassSession, Error>? = await run { Result { try c.finish(storage: GroupStorage.shared, fetch: f, password: pw, nowMs: now) } }
        guard let made else { return }
        let s: PassSession
        switch made {
        case .success(let m): s = m
        case .failure(PassFfiError.Failed(let m)) where m.contains("already_exists"):
            localCreate = nil; localWords = []; localChallenge = []
            stage = .localLocked
            error = Self.localVaultExistsCopy
            return
        case .failure: error = Self.localSetupFailedCopy; return
        }
        store.localFaceIdDisable()   // the Keychain outlives a deleted app: the secret of an earlier vault is not this one's
        TrashWatchFile.forget([.offline])
        UnsavedLogins.forgetLockedInCopy()   // this vault was not made by a copy
        session = s; localUnlocked = true
        localCreate = nil; localWords = []; localChallenge = []
        biometryAvailable = KeyStore.biometryAvailable
        LocalStoreWatch.shared.start(app: self)
        await ensureKeyEntry(s)   // before the first list: the entry is the first item of a new vault
        await loadVaults(afterLocalCreate: true)
        stage = .localSetup(.faceId)
    }

    /// PI-K13 "Turn on Face ID": a random secret behind biometryCurrentSet, added as the "face-id" secret.
    func localEnableFaceID() async {
        let s = session, st = store
        let ok: Bool? = await run {
            var secret = try st.localFaceIdEnable()
            defer { KeyStore.wipe(&secret) }
            do { try s.localAddSecret(credential: localFaceCredential, secret: secret) }
            catch { st.localFaceIdDisable(); throw error }
            return true
        }
        if ok != nil { error = nil; stage = .localSetup(.autofill) }
    }

    /// Settings > Security "Unlock with Face ID" in an offline vault. On: the master password is the unlock proof
    /// (checked against the vault file), then the same secret and "face-id" credential as the setup step.
    /// Returns false (with `error` set) on a wrong password or when Face ID could not be stored.
    func localSetFaceID(on: Bool, password: String) async -> Bool {
        guard !busy else { return false }
        if !on {
            store.localFaceIdDisable()
            try? session.localRemoveSecret(credential: localFaceCredential)
            error = nil
            return true
        }
        let f = fetch
        let proof: Bool? = await run { (try? PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: password)) != nil }
        guard proof == true else { if error == nil { error = String(localized: "Wrong password.") }; return false }
        return await localStoreFaceSecret()
    }

    private func localStoreFaceSecret() async -> Bool {
        let s = session, st = store
        let ok: Bool? = await run {
            var secret = try st.localFaceIdEnable()
            defer { KeyStore.wipe(&secret) }
            do { try s.localAddSecret(credential: localFaceCredential, secret: secret) }
            catch { st.localFaceIdDisable(); throw error }
            return true
        }
        return ok != nil
    }

    #if DEBUG
    /// DEBUG only (stage "unlock-local-faceid"): the simulator turns Face ID on without a password prompt.
    func debugLocalEnableFaceId() async { _ = await localStoreFaceSecret() }
    #endif

    func localSkipFaceID() { error = nil; stage = .localSetup(.autofill) }
    func localFinishAutoFill() { error = nil; stage = .localSetup(.backup) }
    func localBackToFaceID() { error = nil; stage = .localSetup(.faceId) }

    /// True when a Face ID secret is stored and this offline vault opens with it (no prompt). The Keychain outlives a deleted
    /// app, so a secret can be left from an earlier vault: that is off, and on the lock screen it is removed (AutoFill asks
    /// only for the secret). While unlocked it stays, since turning Face ID on stores the secret first.
    func localFaceIdOn() -> Bool {
        guard localFaceSecretStored() else { return false }
        guard (try? localHasSecret(storage: GroupStorage.shared, credential: localFaceCredential)) == false else { return true }
        if !localUnlocked { store.localFaceIdDisable() }
        return false
    }

    private func localFaceSecretStored() -> Bool {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                kSecAttrService as String: "io.beebeeb.pass.vault",
                                kSecAttrAccount as String: "local-bio-secret",
                                kSecUseDataProtectionKeychain as String: true,
                                kSecUseAuthenticationUI as String: kSecUseAuthenticationUIFail,
                                kSecReturnAttributes as String: true]
        let st = SecItemCopyMatching(q as CFDictionary, nil)
        return st == errSecSuccess || st == errSecInteractionNotAllowed
    }

    private func openLocal(_ s: PassSession) async {
        session = s; localUnlocked = true; error = nil
        upgradeResume = s.upgradePending()
        #if DEBUG
        if UserDefaults.standard.bool(forKey: "BBDebugUpgrade") { upgradeResume = true }   // opens the Turn on sync flow without Settings
        #endif
        stage = .unlocked
        LocalStoreWatch.shared.start(app: self)
        await saveWaiting()
        await loadVaults()
        ensureKeyEntryLater(s)   // a vault from before the entry gets it now, words from its own sealed copy
    }

    /// Passwords AutoFill kept because it could not write them go into the open offline vault, as its sheet promised.
    func saveWaiting() async {
        guard localUnlocked, stage == .unlocked else { return }
        let s = session
        await Task.detached { UnsavedLogins.flush(session: s) }.value
    }

    /// Said where the offline vault's words are shown: a password AutoFill kept during Go offline opens only in the account.
    func lockedInCopyNote() async -> String? {
        guard localUnlocked else { return nil }
        let s = session
        return await Task.detached { UnsavedLogins.lockedInCopyNote(session: s) }.value
    }

    /// po-i6, after `upgradeFinalize`: the session is the account session. Seals the account master and the session as at
    /// sign-in, and removes the offline vault's Face ID secret (its credential went with the wiped vault file).
    /// What the account entry keeps on this device after the upgrade. A Pass-made password is never stored (nor known to
    /// the person), so that entry opens with the Face ID / passcode secret alone; a typed one is sealed as before, and
    /// Face ID is carried over when the offline vault had it (else the first lock would leave only a password nobody knows).
    enum SealPlan: Equatable { case password, passwordAndFaceId, linked }
    nonisolated static func sealPlan(faceOn: Bool, generated: Bool) -> SealPlan {
        generated ? .linked : (faceOn ? .passwordAndFaceId : .password)
    }

    /// `faceWasOn`: the offline vault had Face ID before the upgrade (read by the caller, since finalize wipes the local store).
    func sealAfterUpgrade(email: String, password pw: String, generated: Bool = false, faceWasOn: Bool? = nil) async -> Bool {
        let s = session, st = store, device = store.deviceId
        let plan = Self.sealPlan(faceOn: faceWasOn ?? localFaceIdOn(), generated: generated)
        let ok: Bool? = await run {
            switch plan {
            case .linked:
                try st.linkedEnable { try s.sealMasterKeySecret(secret: $0) }
                st.saveLinked(session: try s.sealSession(deviceId: device), email: email)
            case .password, .passwordAndFaceId:
                let sealed = try s.sealMasterKey(password: pw)
                let sealedSession = try s.sealSession(deviceId: device)
                st.save(sealed: sealed, session: sealedSession, email: email)
                if plan == .passwordAndFaceId { try st.enableFaceID { try s.sealMasterKeySecret(secret: $0) } }
            }
            return true
        }
        guard ok != nil else { return false }
        faceIdEnabled = store.faceIdEnabled
        self.email = email
        return true
    }

    /// pass-apple-127, Go offline / Keep a copy: called the moment `downgradeRun` returns. The session is the new local vault
    /// now, so the account leaves this iPhone here, WITHOUT `session.signOut()` and without leaving the full-screen flow.
    /// The switch comes first and does not wait for anything: a kill or lock after it leaves a normal offline vault
    /// (relaunch shows PI-O04). Telling the server comes last. Safe to call twice.
    func handOffToLocal() async {
        guard !localUnlocked else { return }
        TrashSweep.shared.stop(); TrashWatchFile.forget()
        // Taken now: a sign-in while the calls at the end wait must not lose its own session to this logout.
        let f = fetch, bearer = f.takeToken()
        linkTask?.cancel(); wantsLink = false; link = nil
        live.stop()
        store.wipe()
        store.localFaceIdDisable()   // left from an earlier offline vault; the flow turns Face ID on after this
        ItemCache.clear()   // the account's sealed item cache goes with its keys, as in signOut()
        VaultRowsCache.clear()
        PassAccessStore.follow(false)
        access.forget()
        LoginUsage.removeAll()
        LastFill.clear()
        password = ""; email = ""
        SharedGate.invites = 0
        faceIdEnabled = false; faceIdFailed = false
        localUnlocked = true
        error = nil
        objectWillChange.send()
        selected = nil; items = []; vaults = []; leftMarker = nil; sharedVaultIds = []
        // The copy has the same vault ids at lower revisions: a list held from the account would never see a change.
        VaultIndex.shared.clear(); HealthStore.shared.clear(); RecentUse.shared.clear()
        shownRevision = nil
        LocalStoreWatch.shared.start(app: self)
        await PasskeyIdentities.clear()   // before the load, which writes the offline vault's
        // Logins AutoFill could not save in the account go into the offline vault: its vaults have the same ids and keys.
        let s = session
        await Task.detached { UnsavedLogins.flush(session: s) }.value
        await loadVaults()
        offlineCopyEnded()
        // Best effort, each up to 30 s on a weak connection. Not through `run`: its `busy`
        // would keep the offline lock screen shut meanwhile.
        await PushSync.shared.signingOut(fetch: f, bearer: bearer)   // before the revoke: the delete needs the bearer
        if let bearer { await Task.detached { f.revoke(token: bearer) }.value }
    }

    /// pass-apple-127, Turn on sync: called right after `upgradeFinalize` succeeded. The offline vault file is wiped, so a
    /// lock from here (done step, or after a failed seal) goes to the account lock, never to PI-O04. Safe to call twice.
    func handOffToAccount() {
        TrashSweep.shared.stop(); TrashWatchFile.forget()
        UnsavedLogins.forgetLockedInCopy()
        PendingAccount.clear()   // the account has its plan and its vault: nothing waits any more
        store.localFaceIdDisable()   // its credential went with the wiped vault file; the account entry has its own secret
        localUnlocked = false
        // The account has the same vault ids at lower revisions: a list held from the offline vault would never see a change.
        VaultIndex.shared.clear(); HealthStore.shared.clear(); RecentUse.shared.clear()
        shownRevision = nil
        objectWillChange.send()
    }

    /// po-i6 "Open Pass" on the done step: the account vaults open.
    func finishUpgrade() async {
        localUnlocked = false; upgradeResume = false
        vaultTabRequests += 1
        faceIdEnabled = store.faceIdEnabled
        selected = nil
        // From Settings or a resumed run the app is unlocked already, so no stage change starts live sync, purchases and push.
        if stage == .unlocked { applyStageEffect(.startAccount) }
        await finishOffer()
    }

    /// po-i13: the local vault was removed from this device (core call + Face ID Keychain item done): back to Welcome (PI-O01).
    func didRemoveLocalVault() {
        PendingAccount.clear()
        PasskeyIdentities.startClear()   // po-i16: queued now, so any later write lands behind it
        TrashSweep.shared.stop(); TrashWatchFile.forget([.offline])
        UnsavedLogins.forgetLockedInCopy()
        ItemCache.clear()
        LoginUsage.removeAll()
        session.lock()
        session = PassSession.signedOut(fetch: fetch)
        items = []; vaults = []; selected = nil
        localUnlocked = false; upgradeResume = false; faceIdFailed = false; error = nil
        stage = .signedOut
    }

    /// PI-O04 / PI-O51: Face ID unlock. Returns the alert to show on a miss; nil when unlocked or not applicable.
    func localUnlockFaceID() async -> LocalLockAlert? {
        guard !busy else { return nil }
        var secret: Data
        switch await KeyStore().localFaceIdSecretResult(reason: "Unlock Pass") {
        case .cancelled: return .faceCancelled
        case .failed: return .faceFailed
        case .unavailable: error = "\(Biometry.word) changed on this \(BBDevice.word). Use your password."; return .faceFailed
        case .secret(let d): secret = d
        }
        defer { KeyStore.wipe(&secret) }
        let f = fetch
        guard let s = await run({ try PassSession.localOpenSecret(storage: GroupStorage.shared, fetch: f, credential: localFaceCredential, secret: secret) })
        else { return .faceFailed }
        await openLocal(s)
        return nil
    }

    /// PI-O50 Unlock. A wrong password returns `.wrongPassword` and opens nothing.
    func localUnlockPassword(_ pw: String) async -> LocalLockAlert? {
        guard !busy else { return nil }
        let f = fetch
        guard let s = await run({ try PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: pw) }) else {
            if (error ?? "").contains("wrong") || (error ?? "").contains("Wrong") { error = nil; return .wrongPassword }
            return nil
        }
        await openLocal(s)
        return nil
    }

    /// PI-O05c: the 12 words open the vault file and set the new password (the old one stops working only
    /// when the words are right). A miss returns `.wrongWords`; nothing is changed.
    func localRecover(words: String, newPassword pw: String) async -> LocalLockAlert? {
        guard !busy else { return nil }
        let f = fetch
        guard let s = await run({ try PassSession.localRecover(storage: GroupStorage.shared, fetch: f, phrase: words, newPassword: pw) }) else {
            if (error ?? "").contains("wrong_phrase") || (error ?? "").contains("phrase") { error = nil; return .wrongWords }
            return nil
        }
        await openLocal(s)
        return nil
    }

    /// Leaves the create flow: the vault (PI-O03).
    func localOpenVault() async { await finishOffer() }

    /// The vault file changed (AutoFill saved a login, or this app wrote it): the lists read what is new. The index pulls only the
    /// rows since; the vault on screen loads again only when it shows something else, so a save of the app itself costs one short pull.
    func localStoreChanged() async {
        guard localUnlocked, stage == .unlocked else { return }
        let index = VaultIndex.shared
        await index.refresh(app: self)
        guard localUnlocked, stage == .unlocked, let v = selected else { return }
        if index.all.filter({ $0.vaultId == v.id }) != items { await loadItems() }
    }
}

/// Tells the app that another process (the AutoFill extension) changed the offline vault: when the app comes to the front, and
/// while it is open. The files are replaced by a rename, so watching their folder sees every write; it reads nothing itself.
@MainActor
final class LocalStoreWatch {
    static let shared = LocalStoreWatch()
    private weak var app: AppModel?
    private var source: DispatchSourceFileSystemObject?
    private var front: NSObjectProtocol?
    private var pending: Task<Void, Never>?

    func start(app: AppModel) {
        self.app = app
        if front == nil {
            front = NotificationCenter.default.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.changed()
                    Task { await self?.app?.saveWaiting() }   // what it writes changes the folder: the lists read it then
                }
            }
        }
        // A new folder after an erase is another file: watch the one that is there now.
        source?.cancel(); source = nil
        guard let folder = GroupStorage.shared.folder() else { return }
        let fd = open(folder, O_EVTONLY)
        guard fd >= 0 else { return }
        let s = DispatchSource.makeFileSystemObjectSource(fileDescriptor: fd, eventMask: .write, queue: .main)
        s.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.changed() } }
        s.setCancelHandler { close(fd) }
        s.resume()
        source = s
    }

    /// Several writes in a row (an import) make one reload.
    private func changed() {
        pending?.cancel()
        pending = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 250_000_000)
            guard !Task.isCancelled else { return }
            await self?.app?.localStoreChanged()
        }
    }
}
