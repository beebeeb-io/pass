import Foundation
import LocalAuthentication
import Security
import SwiftUI

/// Offline create steps (PI-K10..K14): 1 Master key (words and the saved tick), 2 Password, 3 Face ID, 4 AutoFill, 5 Import.
enum LocalStep: Int, Equatable { case master = 1, password, faceId, autofill, importFiles }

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

    /// PI-K12 Continue: writes the vault set with "Personal" and opens the session.
    func localFinish(password pw: String) async {
        guard let c = localCreate else { return }
        let f = fetch, now = nowMs
        let s: PassSession? = await run { try c.finish(storage: GroupStorage.shared, fetch: f, password: pw, nowMs: now) }
        guard let s else { return }
        session = s; localUnlocked = true
        localCreate = nil; localWords = []; localChallenge = []
        biometryAvailable = KeyStore.biometryAvailable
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
    func localFinishAutoFill() { error = nil; stage = .localSetup(.importFiles) }
    func localBackToFaceID() { error = nil; stage = .localSetup(.faceId) }

    /// True when a Face ID secret is stored for the offline vault (no prompt).
    func localFaceIdOn() -> Bool {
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
        await loadVaults()
        ensureKeyEntryLater(s)   // a vault from before the entry gets it now, words from its own sealed copy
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
    /// now, so the account sign-out happens here (server revoke while the token is there, passkey identities, KeyStore wipe,
    /// account Face ID) WITHOUT `session.signOut()` and without leaving the full-screen flow. A kill or lock after this
    /// leaves a normal offline vault: relaunch shows PI-O04. Safe to call twice.
    func handOffToLocal() async {
        linkTask?.cancel(); wantsLink = false; link = nil
        if !localUnlocked {
            live.stop()
            let f = fetch
            await PushSync.shared.signingOut(fetch: f)   // before the revoke: the delete needs the bearer
            _ = await run({ f.revoke(); return true })
        }
        await PasskeyIdentities.clear()
        ItemCache.clear()   // the account's sealed item cache goes with its keys, as in signOut()
        LoginUsage.removeAll()
        store.wipe()
        password = ""; email = ""
        SharedGate.invites = 0
        faceIdEnabled = false; faceIdFailed = false
        localUnlocked = true
        error = nil
        objectWillChange.send()
        selected = nil; items = []; vaults = []; leftMarker = nil; sharedVaultIds = []
        await loadVaults()
    }

    /// pass-apple-127, Turn on sync: called right after `upgradeFinalize` succeeded. The offline vault file is wiped, so a
    /// lock from here (done step, or after a failed seal) goes to the account lock, never to PI-O04. Safe to call twice.
    func handOffToAccount() {
        store.localFaceIdDisable()   // its credential went with the wiped vault file; the account entry has its own secret
        localUnlocked = false
        objectWillChange.send()
    }

    /// po-i6 "Open Pass" on the done step: the account vaults open.
    func finishUpgrade() async {
        PendingAccount.clear()   // the account has its plan and its vault: nothing waits any more
        localUnlocked = false; upgradeResume = false
        vaultTabRequests += 1
        faceIdEnabled = store.faceIdEnabled
        selected = nil
        await finishOffer()
    }

    /// po-i13: the local vault was removed from this device (core call + Face ID Keychain item done): back to Welcome (PI-O01).
    func didRemoveLocalVault() {
        PendingAccount.clear()
        PasskeyIdentities.startClear()   // po-i16: queued now, so any later write lands behind it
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
        case .unavailable: error = "Face ID changed on this iPhone. Use your password."; return .faceFailed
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
}
