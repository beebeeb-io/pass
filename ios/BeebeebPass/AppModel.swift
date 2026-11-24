import Foundation
import LocalAuthentication
import Security
import SwiftUI

enum SignUpStep: Int { case email = 1, verify, terms, password, phrase, device, creating, done }

/// Offline create steps (PI-K10..K14): 1 Master key (words, then confirm 3), 2 Password, 3 Face ID, 4 Import.
enum LocalStep: Int, Equatable { case master = 1, confirm, password, faceId, importFiles }
enum LinkPhase: Equatable { case waiting, approved, denied, expired }
struct LinkInfo: Equatable {
    let id: String, qrPath: String, size: Int, code: String, deadline: Date
    var phase: LinkPhase
}

enum Stage: Equatable {
    case signedOut     // Welcome (PI-O01), or SignInView once "Sign in" was chosen
    case localSetup(LocalStep)   // PI-K10..K14: first run offline
    case localLocked   // PI-O04: the offline vault exists on this iPhone
    case signUp        // PI-A31..A44 in-app account creation
    case secondFactor
    case recovery      // signed in on this device, master key not here yet
    case locked
    case faceIdOffer   // PI-01d/e: optional step 2 after the first sign-in
    case unlocked
}

/// All logic goes through the uniffi session (crypto, OPAQUE, sync). This only holds screen state and
/// the sealed blobs the session hands out; the blobs are ciphertext, wiped on sign-out.
@MainActor
final class AppModel: ObservableObject {
    @Published var stage: Stage = .signedOut
    @Published var busy = false
    @Published var error: String?
    @Published var email = ""
    @Published var items: [VaultItem] = []
    @Published var vaults: [VaultInfo] = []
    @Published var selected: VaultInfo?
    @Published var unlockWait: Date?
    @Published var faceIdEnabled = false
    @Published var faceIdFailed = false
    @Published var biometryAvailable = KeyStore.biometryAvailable
    @Published var showSignIn = false
    @Published var localWords: [String] = []
    @Published var localChallenge: [Int] = []
    @Published var wrongWords = false
    @Published var upgradeResume = false   // an upgrade journal is in the offline vault: offer Resume (po-i6)
    private var localCreate: LocalCreate?
    #if DEBUG
    /// `-BBDebugStage <name>` (DEBUG only, compiled out of Release): opens a frame state the simulator cannot reach by hand.
    let debugStage: String? = UserDefaults.standard.string(forKey: "BBDebugStage")
    #endif

    private(set) var session: PassSession
    @Published var signUpStep: SignUpStep = .email
    @Published var recoveryPhrase: [String] = []
    @Published var challenge: [Int] = []
    @Published var minPassword = 12
    @Published var codeLength = 6
    @Published var resent = false
    private(set) var localUnlocked = false
    @Published var link: LinkInfo?          // PI-A07..A10, shown by SignInView while set
    private var linkTask: Task<Void, Never>?
    private var wantsLink = false           // second factor in the middle of an other-device sign-in
    private var signUp: PassSignUp?
    private var finished: PassSession?   // account created by core finish; only the local seal may be retried
    private var termsDone = false
    private let fetch: URLSessionFetch
    private var password = ""
    private let store = KeyStore()

    nonisolated static var apiBase: String {
        ProcessInfo.processInfo.environment["BB_API_BASE"]
            ?? (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
    }

    init() {
        fetch = URLSessionFetch(base: Self.apiBase)
        session = PassSession.signedOut(fetch: fetch)
        if store.sealed != nil { email = store.email ?? ""; stage = .locked; faceIdEnabled = store.faceIdEnabled }
        else if localExists(storage: GroupStorage.shared) { stage = .localLocked }
        #if DEBUG
        applyDebugStage()
        PasskeyDebug.runSelfCheckIfRequested()   // po-i16
        #endif
    }

    /// The `-BBDebugStage` name in Debug builds, nil in Release.
    var debugStageName: String? {
        #if DEBUG
        return debugStage
        #else
        return nil
        #endif
    }

    private func run<T>(_ work: @escaping @Sendable () throws -> T) async -> T? {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { self.error = Self.message(error); return nil }
    }

    nonisolated static func message(_ e: Error) -> String {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        case PassFfiError.Conflict: raw = "conflict"
        case FetchError.Network(let m): raw = m
        default: raw = "\(e)"
        }
        if raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") {
            return "Wrong email or password."
        }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return "You're offline. Check your connection and try again."
        }
        if raw.contains("invalid recovery phrase") { return "That master key doesn't match this account. Check each word and try again." }
        if raw.contains("wrong_words") { return "These words don't match your master key. Check them against what you saved." }
        if raw.contains("code") && (raw.contains("invalid") || raw.contains("expired") || raw.contains("wrong")) {
            return "That code is wrong or expired. Check it or ask for a new one."
        }
        if raw.contains("rate_limited") { return "Too many tries. Wait a moment and try again." }
        return raw.isEmpty ? "Something went wrong." : raw
    }

    // MARK: sign-in

    func signIn(email: String, password: String) async {
        let s = session
        guard let r = await run({ try s.signIn(email: email, password: password) }) else { return }
        self.email = email; self.password = password
        stage = (r == .secondFactor) ? .secondFactor : .recovery
    }

    func verifySecondFactor(_ code: String) async {
        let s = session
        guard await run({ try s.verifySecondFactor(code: code) }) != nil else { return }
        if wantsLink { wantsLink = false; stage = .signedOut; await beginLink(); return }
        stage = .recovery
    }

    // MARK: sign in with another device (PI-A07..A10)

    /// The server starts a link only for a signed-in session: password sign-in first, then the QR.
    func signInViaDevice(email: String, password: String) async {
        let s = session
        guard let r = await run({ try s.signIn(email: email, password: password) }) else { return }
        self.email = email; self.password = password
        if r == .secondFactor { wantsLink = true; stage = .secondFactor; return }
        await beginLink()
    }

    /// New code (first time, "Ask again", "Get a new code"): 300 s lifetime, polled every 2 s.
    func beginLink() async {
        linkTask?.cancel()
        if let old = link { let s = session; let id = old.id; _ = await run({ s.linkCancel(linkId: id); return true }) }
        let s = session, name = UIDevice.current.name
        guard let j = await run({ try s.linkStart(deviceName: name) }),
              let o = try? JSONSerialization.jsonObject(with: Data(j.utf8)) as? [String: Any],
              let id = o["link_id"] as? String, let qr = o["qr_svg_path"] as? String,
              let size = o["size"] as? Int, let code = o["code"] as? String else { return }
        link = LinkInfo(id: id, qrPath: qr, size: size, code: code, deadline: Date().addingTimeInterval(300), phase: .waiting)
        linkTask = Task { [weak self] in await self?.pollLink(id) }
    }

    private func pollLink(_ id: String) async {
        var failures = 0
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled, let l = link, l.id == id, l.phase == .waiting else { return }
            if Date() >= l.deadline { await endLink(id, .expired); return }
            let s = session
            do {
                let st = try await Task.detached { try s.linkPoll(linkId: id) }.value
                failures = 0
                switch st {
                case "approved": await finishLink(id); return
                case "denied": await endLink(id, .denied); return
                case "expired": await endLink(id, .expired); return
                default: break
                }
            } catch let e {
                failures += 1
                if failures >= 5 { self.error = Self.message(e); await endLink(id, .expired); return }
            }
        }
    }

    private func endLink(_ id: String, _ phase: LinkPhase) async {
        let s = session
        _ = await run({ s.linkCancel(linkId: id); return true })
        if link?.id == id { link?.phase = phase }
    }

    private func finishLink(_ id: String) async {
        let s = session, pw = password, device = store.deviceId
        let ok: (Data, Data)? = await run {
            let sealed = try s.linkFinish(linkId: id, password: pw)
            return (sealed, try s.sealSession(deviceId: device))
        }
        guard let (sealed, sealedSession) = ok else { await endLink(id, .expired); return }
        store.save(sealed: sealed, session: sealedSession, email: email)
        link?.phase = .approved
    }

    /// PI-A08 "Open Pass": same hand-off as the 12-word step.
    func openAfterLink() {
        password = ""; link = nil
        biometryAvailable = KeyStore.biometryAvailable
        stage = .faceIdOffer
    }

    /// Back, or "Use email and password instead": drop the link and the password session.
    func leaveLink() async {
        linkTask?.cancel()
        if let l = link { let s = session; _ = await run({ s.linkCancel(linkId: l.id); return true }) }
        await signOut()
    }

    /// First sign-in on this device: the recovery phrase opens the master key; the password then seals it
    /// (with the session) for the next unlock.
    func finishWithPhrase(_ phrase: String) async {
        let s = session, pw = password, device = store.deviceId
        let ok: (Data, Data)? = await run {
            try s.unlockWithRecoveryPhrase(phrase: phrase.trimmingCharacters(in: .whitespacesAndNewlines).lowercased())
            return (try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device))
        }
        guard let (sealed, sealedSession) = ok else { return }
        store.save(sealed: sealed, session: sealedSession, email: email)
        password = ""
        biometryAvailable = KeyStore.biometryAvailable
        stage = .faceIdOffer
    }

    // MARK: create account (PI-A31..A44)

    func startSignUp() { error = nil; signUp = nil; finished = nil; termsDone = false; signUpStep = .email; stage = .signUp }

    func cancelSignUp() {
        signUp = nil; finished = nil; termsDone = false; recoveryPhrase = []; challenge = []; password = ""; error = nil
        stage = .signedOut
    }

    /// Back past a completed core step (password/phrase): the core flow is forward-only, so start over cleanly.
    func restartSignUp(message: String) {
        guard finished == nil else { return }
        signUp = nil; termsDone = false; recoveryPhrase = []; challenge = []; password = ""
        signUpStep = .email
        error = message
    }

    func signUpEmail(_ email: String) async {
        let f = fetch
        guard let su = await run({ try signUpStart(fetch: f, email: email) }) else { return }
        signUp = su; self.email = email
        codeLength = Int((try? su.codeLength()) ?? 6)
        minPassword = Int((try? su.minLength()) ?? 12)
        resent = false
        signUpStep = .verify
    }

    func signUpVerify(_ code: String) async {
        guard let su = signUp else { return }
        guard await run({ try su.verifyEmail(code: code) }) != nil else { return }
        signUpStep = .terms
    }

    func signUpResend() async {
        guard let su = signUp else { return }
        resent = await run({ try su.resendCode() }) != nil
    }

    func signUpAcceptTerms() {
        if !termsDone {
            do { try signUp?.acceptTerms() } catch { self.error = Self.message(error); return }
            termsDone = true
        }
        error = nil; signUpStep = .password
    }

    func signUpPassword(_ pw: String) async {
        guard let su = signUp else { return }
        let r: String? = await run { try su.setPassword(password: pw); return try su.phrase() }
        guard let phrase = r else { return }
        password = pw
        recoveryPhrase = phrase.split(separator: " ").map(String.init)
        challenge = ((try? su.challengePositions()) ?? []).map(Int.init)
        signUpStep = .phrase
    }

    func signUpConfirm(_ words: [String]) async {
        guard let su = signUp else { return }
        let w = words.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
        guard await run({ try su.confirmWords(words: w) }) != nil else {
            // A miss may re-roll the asked positions; show the ones core asks for now.
            challenge = ((try? su.challengePositions()) ?? []).map(Int.init)
            return
        }
        signUpStep = .device
    }

    func signUpFinish(deviceName: String) async {
        guard finished != nil || signUp != nil else { return }
        signUpStep = .creating
        let pw = password, device = store.deviceId
        let su = signUp
        let already = finished
        // finish runs once. If sealing then fails, the finished session is kept and only the seal is retried.
        let box = FinishBox()
        let r: (PassSession, Data, Data)? = await run {
            let s: PassSession
            if let already { s = already } else { s = try su!.finish(deviceName: deviceName); box.session = s }
            return (s, try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device))
        }
        if let kept = box.session { finished = kept }
        guard let (s, sealed, sealedSession) = r else { signUpStep = .device; return }
        session = s
        store.save(sealed: sealed, session: sealedSession, email: email)
        signUp = nil; finished = nil; termsDone = false; recoveryPhrase = []; challenge = []; password = ""
        biometryAvailable = KeyStore.biometryAvailable
        signUpStep = .done
    }

    /// PI-A44 "You're in": on to the Face ID offer.
    func signUpDone() { stage = .faceIdOffer }

    // MARK: Face ID

    /// PI-01d "Turn on Face ID": a random secret behind biometryCurrentSet seals a second master-key blob.
    func enableFaceID() async {
        let s = session, st = store
        let ok: Bool? = await run {
            try st.enableFaceID { try s.sealMasterKey(password: $0) }
            return true
        }
        faceIdEnabled = ok != nil && store.faceIdEnabled
        if ok != nil { await finishOffer() }
    }

    func finishOffer() async {
        error = nil
        stage = .unlocked
        await loadVaults()
    }

    func disableFaceID() { store.disableFaceID(); faceIdEnabled = false }

    /// PI-02 / 02b: Face ID unlock. A miss leaves the screen locked with the password fallback.
    func unlockWithFaceID() async {
        guard faceIdEnabled, !busy, let sealedBio = store.sealedBio, let sealedSession = store.sealedSession else { return }
        let secret: String
        do { secret = try await store.faceIdSecret(reason: "Unlock Beebeeb Pass") }
        catch KeyStore.BioError.gone { disableFaceID(); error = "Face ID changed on this iPhone. Use your password."; return }
        catch { faceIdFailed = true; return }
        faceIdFailed = false
        let s = session, device = store.deviceId
        let ok: Bool? = await run {
            try s.unlockPassword(sealed: sealedBio, password: secret, sealedSession: sealedSession, deviceId: device)
            return true
        }
        guard ok != nil else {
            if session.lockState() == "vault_closed" { await signOut() }
            return
        }
        stage = .unlocked
        await loadVaults()
    }

    // MARK: lock

    func lock() {
        Task { await PasskeyIdentities.clear() }   // po-i16
        session.lock(); items = []; vaults = []; selected = nil
        faceIdFailed = false
        if localUnlocked {
            // Offline vault: drop the session so no key stays in memory; PI-O04 opens a fresh one.
            session = PassSession.signedOut(fetch: fetch)
            localUnlocked = false
            stage = .localLocked
        } else { stage = .locked }
    }

    func unlock(password: String) async {
        guard let sealed = store.sealed, let sealedSession = store.sealedSession else { stage = .signedOut; return }
        let s = session, device = store.deviceId
        let ok: Bool? = await run {
            try s.unlockPassword(sealed: sealed, password: password, sealedSession: sealedSession, deviceId: device)
            return true
        }
        guard ok != nil else {
            let a = session.attemptState()
            if a.waitUntilMs > 0 { unlockWait = Date(timeIntervalSince1970: Double(a.waitUntilMs) / 1000) }
            if session.lockState() == "vault_closed" { await signOut() }
            return
        }
        unlockWait = nil
        faceIdFailed = false
        stage = .unlocked
        await loadVaults()
    }

    // MARK: vault

    func loadVaults() async {
        let s = session
        guard let json = await run({ try s.listVaults() }), let list = try? Decode.vaults(json) else { return }
        var list2 = list
        if list2.isEmpty && !localUnlocked {
            // A new account owns no vault: create "Personal" (as desktop does). Never over an empty list caused
            // by travel mode, and never when the travel state is unknown.
            // A server without the settings route (404) has no travel mode; any other failure stops here.
            let travelling: Bool? = await Task.detached {
                do { return try s.travelState() } catch { return "\(error)".contains("404") ? false : nil }
            }.value
            if travelling == false,
               await run({ try s.createVault(name: "Personal", icon: "") }) != nil,
               let json2 = await run({ try s.listVaults() }), let l2 = try? Decode.vaults(json2) {
                list2 = l2
            }
        }
        vaults = list2
        if selected == nil { selected = list2.first }
        await loadItems()
    }

    func loadItems() async {
        guard let v = selected else { items = []; return }
        let s = session
        guard let json = await run({ try s.pullItems(vaultId: v.id, since: 0) }),
              let list = try? Decode.items(json, vault: v.id) else { return }
        items = list.sorted { $0.item.title.localizedCaseInsensitiveCompare($1.item.title) == .orderedAscending }
        Task { await PasskeyIdentities.sync(session: s) }   // po-i16: after unlock and every save/delete
    }

    func totp(_ secret: String) -> TotpState? {
        try? totpState(secretOrUri: secret, unixSecs: UInt64(Date().timeIntervalSince1970))
    }

    // MARK: sign-out

    func signOut() async {
        if localUnlocked { lock(); return }   // an offline vault has no account to sign out of
        linkTask?.cancel(); wantsLink = false; link = nil
        let f = fetch
        _ = await run({ f.revoke(); return true })
        await PasskeyIdentities.clear()   // po-i16
        session.signOut()
        store.wipe()
        items = []; vaults = []; selected = nil; password = ""; email = ""
        faceIdEnabled = false; faceIdFailed = false
        showSignIn = true
        stage = .signedOut
    }
}

private final class FinishBox: @unchecked Sendable { var session: PassSession? }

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
            localChallenge = try c.challengePositions().map(Int.init)
            stage = .localSetup(.master)
        } catch { self.error = Self.message(error) }
    }

    /// Back on step 1: nothing was written, drop the LocalCreate.
    func cancelLocalSetup() {
        localCreate = nil; localWords = []; localChallenge = []; wrongWords = false; error = nil
        stage = .signedOut
    }

    func localSetupBack(to step: LocalStep) { error = nil; wrongWords = false; stage = .localSetup(step) }

    /// PI-K11: `answers` are in the order of the asked positions. A miss shows PI-K11b.
    func localConfirm(_ answers: [String]) {
        guard let c = localCreate else { return }
        let a = answers.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
        do {
            try c.confirmWords(answers: a)
            wrongWords = false; error = nil
            stage = .localSetup(.password)
        } catch {
            if "\(error)".contains("wrong_words") { wrongWords = true; self.error = nil }
            else { self.error = Self.message(error) }
            // A miss may re-roll the asked positions; ask the ones the crate asks now.
            localChallenge = ((try? c.challengePositions()) ?? []).map(Int.init)
        }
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
        await loadVaults()
        stage = .localSetup(.faceId)
    }

    /// PI-K13 "Turn on Face ID": a random secret behind biometryCurrentSet, added as the "face-id" secret.
    func localEnableFaceID() async {
        let s = session, st = store
        let ok: Bool? = await run {
            let secret = try st.localFaceIdEnable()
            do { try s.localAddSecret(credential: localFaceCredential, secret: secret) }
            catch { st.localFaceIdDisable(); throw error }
            return true
        }
        if ok != nil { error = nil; stage = .localSetup(.importFiles) }
    }

    func localSkipFaceID() { error = nil; stage = .localSetup(.importFiles) }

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
    }

    /// po-i6, after `upgradeFinalize`: the session is the account session. Seals the account master and the session as at
    /// sign-in, and removes the offline vault's Face ID secret (its credential went with the wiped vault file).
    func sealAfterUpgrade(email: String, password pw: String) async -> Bool {
        let s = session, device = store.deviceId
        let r: (Data, Data)? = await run { (try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device)) }
        guard let (sealed, sealedSession) = r else { return false }
        store.save(sealed: sealed, session: sealedSession, email: email)
        store.localFaceIdDisable()
        self.email = email
        return true
    }

    /// po-i6 "Open Pass" on the done step: the account vaults open.
    func finishUpgrade() async {
        localUnlocked = false; upgradeResume = false
        faceIdEnabled = store.faceIdEnabled
        selected = nil
        await finishOffer()
    }

    /// po-i13: the local vault was removed from this device (core call + Face ID Keychain item done): back to Welcome (PI-O01).
    func didRemoveLocalVault() {
        Task { await PasskeyIdentities.clear() }   // po-i16
        session.lock()
        session = PassSession.signedOut(fetch: fetch)
        items = []; vaults = []; selected = nil
        localUnlocked = false; upgradeResume = false; faceIdFailed = false; error = nil
        stage = .signedOut
    }

    /// PI-O04 / PI-O51: Face ID unlock. Returns the alert to show on a miss; nil when unlocked or not applicable.
    func localUnlockFaceID() async -> LocalLockAlert? {
        guard !busy else { return nil }
        let secret: Data
        switch await KeyStore().localFaceIdSecretResult(reason: "Unlock Beebeeb Pass") {
        case .cancelled: return .faceCancelled
        case .failed: return .faceFailed
        case .unavailable: error = "Face ID changed on this iPhone. Use your password."; return .faceFailed
        case .secret(let d): secret = d
        }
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

#if DEBUG
extension AppModel {
    /// DEBUG only: opens the stage a frame shows with demo data (no real words, nothing stored).
    fileprivate func applyDebugStage() {
        guard let n = debugStage else { return }
        let demo = ["harbor", "maple", "quiet", "lantern", "orbit", "copper", "meadow", "ribbon", "atlas", "velvet", "thunder", "pebble"]
        switch n {
        case "master-demo": localWords = demo; localChallenge = [3, 7, 11]; stage = .localSetup(.master)
        case "faceid", "faceid-unavailable": stage = .localSetup(.faceId)
        case "import": stage = .localSetup(.importFiles)
        case _ where n.hasPrefix("import-"): stage = .localSetup(.importFiles)
        case "passkey-register": Task { await debugRegisterPasskey() }   // po-i16 real check (PasskeyIdentities.swift)
        case "unlock-local": Task { _ = await localUnlockPassword("debug-pw-1234") }   // po-i13 real check: opens the seeded vault
        case _ where n.hasPrefix("lock-"): stage = .localLocked
        default: break
        }
    }
}
#endif
