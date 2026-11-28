import Foundation
import LocalAuthentication
import Security
import SwiftUI

enum SignUpStep: Int { case email = 1, verify, terms, password, phrase, device, creating, done }

/// Offline create steps (PI-K10..K14): 1 Master key (words, then confirm 3), 2 Password, 3 Face ID, 4 AutoFill, 5 Import.
enum LocalStep: Int, Equatable { case master = 1, confirm, password, faceId, autofill, importFiles }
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
    case autofillOffer // PI-S01: step 3 after the account Face ID offer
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
    @Published var selected: VaultInfo? {
        // Picking a vault clears the "left" marker. The marker is set only by leaveVault or by a vanished shared vault.
        didSet { if selected != nil { leftMarker = nil } }
    }
    /// The vault that was left: the Vault tab shows LeftVaultView (PI-22r) until another is picked.
    @Published var leftMarker: VaultInfo?
    /// Ids of the vaults shared with this account (kept by ShareModel.refresh): only these can be "left".
    var sharedVaultIds: Set<String> = []
    @Published var unlockWait: Date?
    @Published var faceIdEnabled = false
    @Published var faceIdFailed = false
    @Published var biometryAvailable = KeyStore.biometryAvailable
    @Published var showSignIn = false
    @Published var driveCard: DriveCard?
    @Published var continueState: ContinueState = .idle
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
    let store = KeyStore()
    var seam = ContinueSeam.live
    var openedWithCard = false
    var appFetch: URLSessionFetch { fetch }

    nonisolated static var apiBase: String {
        ProcessInfo.processInfo.environment["BB_API_BASE"]
            ?? (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
    }

    init() {
        fetch = URLSessionFetch(base: Self.apiBase)
        session = PassSession.signedOut(fetch: fetch)
        if store.hasAccount { email = store.email ?? ""; stage = .locked; faceIdEnabled = store.faceIdEnabled }
        else if localExists(storage: GroupStorage.shared) { stage = .localLocked }
        #if DEBUG
        applyDebugStage()
        PasskeyDebug.runSelfCheckIfRequested()   // po-i16
        if ProcessInfo.processInfo.environment["BB_DEBUG_INVITE_CHECK"] == "1" {
            let fails = InviteMap.selfCheck() + Self.stateCheck()
            try? (fails.isEmpty ? "invite-check: ok" : "invite-check: FAIL " + fails.joined(separator: "; ")).write(toFile: NSTemporaryDirectory() + "invite-check.txt", atomically: true, encoding: .utf8)
        }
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

    func persistLinked(_ s: PassSession, email: String) throws {
        let device = store.deviceId
        try store.linkedEnable { try s.sealMasterKey(password: $0) }
        store.saveLinked(session: try s.sealSession(deviceId: device), email: email)
    }

    func run<T>(_ work: @escaping @Sendable () throws -> T) async -> T? {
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
        if raw.contains("unknown vault") { return SharedGate.vaultGone }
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
        return calm(raw)
    }

    /// Raw core or server text ("http 409: {...}", "bad format ...") never reaches the person.
    nonisolated static func calm(_ raw: String) -> String {
        let r = raw.lowercased()
        let technical = ["http ", "{", "}", "bad format", "peer_key", "invite_not", "status ", "error domain", "0x", "::", "exception"]
        if raw.isEmpty || technical.contains(where: { r.contains($0) }) { return "Something went wrong. Nothing was changed. Try again in a moment." }
        return raw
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

    /// Same rule as offline: the checkbox is the only step; core's confirm is fed the words it made.
    func signUpPhraseSaved() async {
        guard let su = signUp else { return }
        let a = challenge.map { $0 >= 1 && $0 <= recoveryPhrase.count ? recoveryPhrase[$0 - 1] : "" }
        guard await run({ try su.confirmWords(words: a) }) != nil else { return }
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
        if ok != nil { endFaceIdOffer() }
    }

    /// Account Face ID offer done (on, skipped or unavailable): the AutoFill offer is next.
    func endFaceIdOffer() { error = nil; stage = .autofillOffer }

    func finishOffer() async {
        error = nil
        stage = .unlocked
        loadPeers()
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
        loadPeers()
        await loadVaults()
    }

    // MARK: peer pins (core's peer store, sealed under the master key, kept in the keychain)

    /// After unlock, before invites/finish: puts the saved pins back into core's store.
    func loadPeers() {
        PeerPersist.load(blob: store.peers.flatMap { String(data: $0, encoding: .utf8) }, into: session.peersLoad)
    }

    /// After accept and finish (and any call that pins): saves the sealed pins when core says they changed.
    func savePeersIfDirty() {
        let s = session, st = store
        PeerPersist.save(dirty: s.peersDirty, blob: s.peersBlob, write: { st.savePeers(Data($0.utf8)) }, saved: s.peersSaved)
    }

    // MARK: lock

    func lock() {
        PasskeyIdentities.invalidate()   // pa-112: a sync in flight must not write after this lock; the identities stay (Guus 2026-11-27)
        session.lock(); items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []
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
        loadPeers()
        await loadVaults()
    }

    // MARK: vault

    /// `afterLocalCreate`: the offline create loads its new vault while the stage is still a setup step (canLoadVaults stays unlocked-only).
    func loadVaults(afterLocalCreate: Bool = false) async {
        let s = session
        // A foreground reload can land on a session that just auto-locked: do nothing, so Face ID's prompt is not blocked.
        guard afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
        guard let json = await run({ try s.listVaults() }), let list = try? Decode.vaults(json) else { return }
        guard afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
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
        if let sel = selected, !list2.contains(where: { $0.id == sel.id }) {
            selected = nil; items = []
            leftMarker = Self.leftMarker(vanished: sel, shared: sharedVaultIds)
        }
        if selected == nil && leftMarker == nil { selected = list2.first }
        await loadItems()
    }

    /// "You left this vault" only for a vault that was shared with this account; any other vanished vault (hidden by travel mode) gives no marker.
    nonisolated static func leftMarker(vanished: VaultInfo, shared: Set<String>) -> VaultInfo? {
        shared.contains(vanished.id) ? vanished : nil
    }

    /// A reload only runs on an unlocked session; on a locked one it would set busy and a raw "locked" error.
    nonisolated static func canLoadVaults(stage: Stage) -> Bool { stage == .unlocked }

    func loadItems() async {
        guard let v = selected else { items = []; return }
        let s = session
        guard let json = await run({ try s.pullItems(vaultId: v.id, since: 0) }),
              let list = try? Decode.items(json, vault: v.id) else { return }
        items = list.sorted { $0.item.title.localizedCaseInsensitiveCompare($1.item.title) == .orderedAscending }
        Task { await PasskeyIdentities.sync(session: s) }   // po-i16: after unlock and every save/delete
    }

    /// Every return to the foreground (App.swift, after `AutoFillStatus.refresh()`): writes the identities when unlocked and
    /// AutoFill is on. iOS may have changed the store while Pass was away.
    func writeIdentitiesOnForeground() async {
        guard stage == .unlocked, AutoFillStatus.shared.isOn else { return }
        await PasskeyIdentities.sync(session: session)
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
        LoginUsage.removeAll()
        session.signOut()
        store.wipe()
        items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []; password = ""; email = ""
        SharedGate.invites = 0
        faceIdEnabled = false; faceIdFailed = false
        showSignIn = true
        stage = .signedOut
        await detectDrive()   // Drive may still be signed in: show the "Continue as" card without a relaunch
    }
}

#if DEBUG
extension AppModel {
    /// State mapping of the review fixes (2), (3), (5), run with BB_DEBUG_INVITE_CHECK=1; returns what is wrong.
    @MainActor static func stateCheck() -> [String] {
        var bad: [String] = []
        func eq<T: Equatable>(_ a: T, _ b: T, _ what: String) { if a != b { bad.append("\(what): \(a) != \(b)") } }
        eq(canLoadVaults(stage: .locked), false, "no reload while locked")
        eq(canLoadVaults(stage: .unlocked), true, "reload while unlocked")
        let a = VaultInfo(id: "a", name: "A", icon: nil)
        eq(leftMarker(vanished: a, shared: []), nil, "own vault that vanished is not left")
        eq(leftMarker(vanished: a, shared: ["a"]), a, "shared vault that vanished is left")
        eq(calm("http 409: {\"error\":\"x\"}"), "Something went wrong. Nothing was changed. Try again in a moment.", "raw http text is hidden")
        eq(calm("bad format"), "Something went wrong. Nothing was changed. Try again in a moment.", "bad format is hidden")
        let m = ShareModel()
        m.scopeOwner(to: "A")
        m.vaultInvites = [InviteRow(id: "i1", vaultId: "A", status: "pending")]
        m.gone = [InviteRow(id: "i2", vaultId: "A", status: "declined")]
        m.ownerNotice = InviteNotice(kind: .info, title: "t", text: "t", id: "o")
        m.ownerSeen = ["i1": m.vaultInvites[0]]
        eq(m.scopeOwner(to: "A"), false, "same vault keeps its invites")
        eq(m.vaultInvites.count, 1, "same vault keeps its invites (count)")
        eq(m.scopeOwner(to: "B"), true, "other vault clears")
        eq(m.vaultInvites.count + m.gone.count + m.ownerSeen.count, 0, "vault B starts empty")
        eq(m.ownerNotice == nil, true, "vault B has no notice")
        return bad
    }
}
#endif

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

    /// First-time setup shows the words and asks only for the "I saved my master key" checkbox. Core still gates
    /// `finish` on its confirm step, so the client hands it the words it just made at the asked positions (no weaker check).
    func localMasterSaved() {
        guard let c = localCreate else { return }
        let a = localChallenge.map { $0 >= 1 && $0 <= localWords.count ? localWords[$0 - 1] : "" }
        do {
            try c.confirmWords(answers: a)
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
        await loadVaults(afterLocalCreate: true)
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
        if ok != nil { error = nil; stage = .localSetup(.autofill) }
    }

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

    /// pass-apple-127, Go offline / Keep a copy: called the moment `downgradeRun` returns. The session is the new local vault
    /// now, so the account sign-out happens here (server revoke while the token is there, passkey identities, KeyStore wipe,
    /// account Face ID) WITHOUT `session.signOut()` and without leaving the full-screen flow. A kill or lock after this
    /// leaves a normal offline vault: relaunch shows PI-O04. Safe to call twice.
    func handOffToLocal() async {
        linkTask?.cancel(); wantsLink = false; link = nil
        if !localUnlocked {
            let f = fetch
            _ = await run({ f.revoke(); return true })
        }
        await PasskeyIdentities.clear()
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
        localUnlocked = false
        objectWillChange.send()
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
        PasskeyIdentities.startClear()   // po-i16: queued now, so any later write lands behind it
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
        case "autofill-offer": stage = .autofillOffer
        case "autofill-local": stage = .localSetup(.autofill)
        case "import": stage = .localSetup(.importFiles)
        case _ where n.hasPrefix("import-"): stage = .localSetup(.importFiles)
        case "lock-race-check", "lock-race-check-broken":   // pa-112 proof: logs the identity count after a lock during a sync
            Task { let n = await PasskeyIdentities.debugLockRaceCheck(broken: n.hasSuffix("broken")); NSLog("pa112-lock-race identities=%d", n) }
        case "passkey-register": Task { await debugRegisterPasskey() }   // po-i16 real check (PasskeyIdentities.swift)
        case "usage-roundtrip": Task { await debugUsageRoundtrip() }   // task 57 real check (VaultViews.swift)
        case "unlock-local": Task { _ = await localUnlockPassword("debug-pw-1234") }   // po-i13 real check: opens the seeded vault
        case _ where n.hasPrefix("drive-") || n.hasPrefix("continue-") || n.hasPrefix("linked-"):
            applyDriveDebugStage(n)
        case _ where n.hasPrefix("lock-"): stage = .localLocked
        default: break
        }
    }
}

extension AppModel {
    /// pass-drive-signin stages (06 captures with these; 05 keeps them). Demo card for demo@beebeeb.io.
    fileprivate func applyDriveDebugStage(_ n: String) {
        let card = DriveCard(email: "demo@beebeeb.io", initial: "D", faceID: n != "drive-card-passcode")
        let stageCard = n == "continue-prompting-passcode" ? DriveCard(email: card.email, initial: card.initial, faceID: false) : card
        switch n {
        case "drive-card", "drive-card-passcode": stage = .signedOut; showSignIn = true; driveCard = card
        case "drive-first-launch": stage = .signedOut; showSignIn = true; driveCard = card   // sign-in with the card instead of Welcome
        case "continue-prompting": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .prompting
        case "continue-prompting-passcode": stage = .signedOut; showSignIn = true; driveCard = DriveCard(email: card.email, initial: card.initial, faceID: false); continueState = .prompting
        case "continue-failed": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .failed
        case "continue-cancelled": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .cancelled
        case "continue-offline": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .offline
        case "continue-not-enabled": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .notEnabled
        case "linked-lock": email = card.email; stage = .locked
        case "linked-lock-failed": email = card.email; stage = .locked; faceIdFailed = true
        case "linked-gone": stage = .signedOut; showSignIn = true; error = "Sign in again to open Pass"
        default: break
        }
        // detectDrive() (App.swift .task) clears the card when no Drive is installed (simulator); put it back.
        if n.hasPrefix("drive-") || n.hasPrefix("continue-") {
            Task { @MainActor in try? await Task.sleep(nanoseconds: 1_000_000_000); self.driveCard = self.driveCard ?? stageCard }
        }
    }
}
#endif
