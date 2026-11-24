import Foundation
import SwiftUI

enum SignUpStep: Int { case email = 1, verify, terms, password, phrase, device, creating, done }

enum LinkPhase: Equatable { case waiting, approved, denied, expired }
struct LinkInfo: Equatable {
    let id: String, qrPath: String, size: Int, code: String, deadline: Date
    var phase: LinkPhase
}

enum Stage: Equatable {
    case signedOut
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

    private(set) var session: PassSession
    @Published var signUpStep: SignUpStep = .email
    @Published var recoveryPhrase: [String] = []
    @Published var challenge: [Int] = []
    @Published var minPassword = 12
    @Published var codeLength = 6
    @Published var resent = false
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
        #if DEBUG
        if ProcessInfo.processInfo.environment["BB_DEBUG_INVITE_CHECK"] == "1" {
            let fails = InviteMap.selfCheck() + Self.stateCheck()
            try? (fails.isEmpty ? "invite-check: ok" : "invite-check: FAIL " + fails.joined(separator: "; ")).write(toFile: NSTemporaryDirectory() + "invite-check.txt", atomically: true, encoding: .utf8)
        }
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
        if raw.contains("unknown vault") { return SharedGate.vaultGone }
        if raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") {
            return "Wrong email or password."
        }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return "You're offline. Check your connection and try again."
        }
        if raw.contains("invalid recovery phrase") { return "That phrase doesn't match this account. Check each word and try again." }
        if raw.contains("wrong_words") { return "Those words don't match your phrase. Check the numbers and try again." }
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
        session.lock(); items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []
        faceIdFailed = false
        stage = .locked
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

    func loadVaults() async {
        let s = session
        // A foreground reload can land on a session that just auto-locked: do nothing, so Face ID's prompt is not blocked.
        guard Self.canLoadVaults(stage: stage) else { return }
        guard let json = await run({ try s.listVaults() }), let list = try? Decode.vaults(json) else { return }
        guard Self.canLoadVaults(stage: stage) else { return }
        var list2 = list
        if list2.isEmpty {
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
    }

    func totp(_ secret: String) -> TotpState? {
        try? totpState(secretOrUri: secret, unixSecs: UInt64(Date().timeIntervalSince1970))
    }

    // MARK: sign-out

    func signOut() async {
        linkTask?.cancel(); wantsLink = false; link = nil
        let f = fetch
        _ = await run({ f.revoke(); return true })
        session.signOut()
        store.wipe()
        items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []; password = ""; email = ""
        SharedGate.invites = 0
        faceIdEnabled = false; faceIdFailed = false
        stage = .signedOut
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
