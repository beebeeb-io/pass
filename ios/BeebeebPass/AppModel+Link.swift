import Foundation
import LocalAuthentication
import Security
import SwiftUI

enum LinkPhase: Equatable { case waiting, approved, denied, expired }
struct LinkInfo: Equatable {
    let id: String, qrPath: String, size: Int, code: String, deadline: Date
    var phase: LinkPhase
    var anon = false   // started with no sign-in: no password anywhere in this link
    var pairing = ""   // XXXXX-XXXXX, the relay's code the approver can type instead of scanning (anonymous links)
}

extension AppModel {
    // MARK: sign in with another device (PI-A07..A10)

    /// The server starts a link only for a signed-in session: password sign-in first, then the QR.
    func signInViaDevice(email: String, password: String) async {
        let s = session
        guard let r = await run({ try s.signIn(email: email, password: password) }) else { return }
        self.email = email; self.password = password
        if r == .secondFactor { wantsLink = true; stage = .secondFactor; return }
        await beginLink()
    }

    /// PI-A07 with nothing typed: the link opens with no session; the approving device gives this one a
    /// session and the master key. Nothing about an account is known here until it is approved.
    func signInWithoutPassword() async { await beginLink(anon: true) }

    /// New code (first time, "Ask again", "Get a new code"): 300 s lifetime, polled every 2 s.
    func beginLink(anon: Bool? = nil) async {
        let anon = anon ?? (link?.anon ?? false)
        linkTask?.cancel()
        if let old = link { let s = session; let id = old.id; _ = await run({ s.linkCancel(linkId: id); return true }) }
        let s = session, name = UIDevice.current.name
        guard let j = await run({ try (anon ? s.linkStartAnon(deviceName: name) : s.linkStart(deviceName: name)) }),
              let o = try? JSONSerialization.jsonObject(with: Data(j.utf8)) as? [String: Any],
              let id = o["link_id"] as? String, let qr = o["qr_svg_path"] as? String,
              let size = o["size"] as? Int, let code = o["code"] as? String else { return }
        link = LinkInfo(id: id, qrPath: qr, size: size, code: code, deadline: Date().addingTimeInterval(300), phase: .waiting, anon: anon,
                        pairing: o["pairing_code"] as? String ?? "")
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
        if link?.anon == true { await finishLinkDevice(id); return }
        let s = session, pw = password, device = store.deviceId
        let ok: (Data, Data)? = await run {
            let sealed = try s.linkFinish(linkId: id, password: pw)
            return (sealed, try s.sealSession(deviceId: device))
        }
        guard let (sealed, sealedSession) = ok else { await endLink(id, .expired); return }
        store.save(sealed: sealed, session: sealedSession, email: email)
        link?.phase = .approved
    }

    /// Anonymous link, approved: adopts the minted session and the key (core), then keeps both behind this
    /// device's Face ID / passcode secret, the same slot a Drive-linked account uses. No password exists.
    private func finishLinkDevice(_ id: String) async {
        let s = session, st = store, device = store.deviceId
        var throwaway = Data(count: 32)   // core seals once under this; the stored blob is made right after, under the keychain secret
        _ = throwaway.withUnsafeMutableBytes { SecRandomCopyBytes(kSecRandomDefault, 32, $0.baseAddress!) }
        let ok: Bool? = await run {
            _ = try s.linkFinishDevice(linkId: id, deviceSecret: throwaway)
            try st.linkedEnable { try s.sealMasterKeySecret(secret: $0) }
            st.saveLinked(session: try s.sealSession(deviceId: device), email: "")
            return true
        }
        throwaway.resetBytes(in: 0..<throwaway.count)
        guard ok != nil else { await endLink(id, .expired); return }
        link?.phase = .approved
    }

    /// PI-A08 "Open Pass": same hand-off as the 12-word step.
    func openAfterLink() {
        if link?.anon == true {   // signed in on this device already: straight to the vault, no Face ID offer
            link = nil; stage = .unlocked; loadPeers(); Task { await loadVaults() }
            return
        }
        password = ""; link = nil
        biometryAvailable = KeyStore.biometryAvailable
        stage = .faceIdOffer
    }

    /// Back, or "Use email and password instead": drop the link and the password session.
    func leaveLink() async {
        linkTask?.cancel()
        let anon = link?.anon == true
        if let l = link { let s = session; _ = await run({ s.linkCancel(linkId: l.id); return true }) }
        if anon { link = nil; error = nil; return }   // nothing was signed in
        await signOut()
    }

    /// PI-K50: "Set up this device" after email + password. The words are proved against the account
    /// (c3 `proveMasterKey`) before anything is opened or stored; wrong words show K51 and store nothing.
    func finishWithPhrase(_ phrase: String) async {
        let s = session, pw = password, device = store.deviceId, f = fetch, em = email
        let words = phrase.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            .split(whereSeparator: { $0.isWhitespace }).map(String.init)
        enum Outcome: Sendable { case wrong, done(Data, Data) }
        let r: Outcome? = await run {
            do { try proveMasterKey(fetch: f, email: em, words: words) }
            catch PassFfiError.MasterKeyMismatch { return .wrong }
            try s.unlockWithRecoveryPhrase(phrase: words.joined(separator: " "))
            return .done(try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device))
        }
        switch r {
        case .none: return
        case .some(.wrong): wrongWords = true; error = Self.wrongWordsCopy; return
        case .some(.done(let sealed, let sealedSession)):
            wrongWords = false
            store.save(sealed: sealed, session: sealedSession, email: email)
            password = ""
            biometryAvailable = KeyStore.biometryAvailable
            stage = .faceIdOffer
        }
    }

    static var wrongWordsCopy: String { String(localized: "These words don't match your master key", comment: "K51 banner title") }

    // MARK: forgot password with the master key (PI-K55..K57)

    /// Words are proved with `recoverStart`; nothing changes until `recoverFinish` sets the new password.
    func recoverVerify(email em: String, phrase: String) async -> Bool {
        let f = fetch
        let ok: Bool? = await run { try recoverStart(fetch: f, email: em, phrase: phrase); return true }
        if ok != nil { email = em }
        return ok != nil
    }

    func recoverSetPassword(_ pw: String) async {
        let device = store.deviceId
        let r: (PassSession, Data, Data)? = await run {
            let s = try recoverFinish(newPassword: pw)
            return (s, try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device))
        }
        guard let (s, sealed, sealedSession) = r else { return }
        session = s
        store.save(sealed: sealed, session: sealedSession, email: email)
        password = ""; showSignIn = false
        biometryAvailable = KeyStore.biometryAvailable
        stage = .faceIdOffer
    }
}

// MARK: approving a sign-in from this (signed-in) device (PI-A12..A17)

/// What the approving screen shows before it approves: from `LinkRequestInfo` (the server's own measures).
struct LinkRequest: Equatable, Identifiable {
    let linkId: String, name: String, kind: String, country: String?
    let createdAt: Date, expiresAt: Date, status: String
    var id: String { linkId }

    init?(json o: [String: Any]) {
        guard let id = o["link_id"] as? String, let name = o["device_name"] as? String else { return nil }
        linkId = id; self.name = name
        kind = o["device_kind"] as? String ?? ""
        country = (o["country"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        createdAt = Date(timeIntervalSince1970: (o["created_at"] as? Double) ?? 0)
        expiresAt = Date(timeIntervalSince1970: (o["expires_at"] as? Double) ?? 0)
        status = o["status"] as? String ?? ""
    }
    static func parse(_ j: String) -> LinkRequest? {
        (try? JSONSerialization.jsonObject(with: Data(j.utf8)) as? [String: Any]).flatMap { LinkRequest(json: $0) }
    }
    static func parseList(_ j: String) -> [LinkRequest] {
        ((try? JSONSerialization.jsonObject(with: Data(j.utf8))) as? [[String: Any]] ?? []).compactMap { LinkRequest(json: $0) }
    }

    /// The country name in the user's language, from the ISO code.
    var countryName: String? {
        country.map { Locale.current.localizedString(forRegionCode: $0) ?? $0 }
    }
    var expired: Bool { status == "expired" || expiresAt < Date() }
}

@MainActor
final class ApproveModel: ObservableObject {
    enum Step: Equatable { case find, review(LinkRequest), approved(LinkRequest), denied(LinkRequest), expired }
    @Published var step: Step = .find
    @Published var working = false
    @Published var error: String?
    @Published var pending: [LinkRequest] = []
    private let app: AppModel
    init(app: AppModel) { self.app = app }

    /// The QR text the camera read, or the pairing code the user typed. A miss is always the server's one 404.
    func find(scanned: String? = nil, pairing: String? = nil) async {
        guard !working else { return }
        working = true; error = nil
        defer { working = false }
        let s = app.session
        let j: String? = try? await Task.detached { () -> String in
            if let q = scanned { return try s.linkLookupBySession(scanned: q) }
            return try s.linkLookupByCode(pairingCode: pairing ?? "")
        }.value
        guard let j, let r = LinkRequest.parse(j) else {
            error = String(localized: "No sign-in request matches that. Check the code, or ask the other device for a new one.")
            return
        }
        step = r.expired ? .expired : .review(r)
    }

    /// Requests this account already claimed and nobody approved (the notification path).
    func loadPending() async {
        let s = app.session
        let j = try? await Task.detached { try s.linkPending() }.value
        pending = (j.map(LinkRequest.parseList) ?? []).filter { !$0.expired }
    }

    /// Face ID (or the passcode) first, then the typed code is answered and the key goes over, encrypted for that device.
    func approve(_ r: LinkRequest, code: String) async {
        guard !working else { return }
        working = true; error = nil
        defer { working = false }
        let ctx = LAContext()
        do {
            try await ctx.evaluatePolicy(.deviceOwnerAuthentication,
                                         localizedReason: String(localized: "Approve Pass on \(r.name)"))
        } catch { return }   // cancelled: stay on the request, nothing was sent
        let s = app.session, id = r.linkId, c = code.trimmingCharacters(in: .whitespaces)
        let outcome: String? = await Task.detached { () -> String? in
            for _ in 0..<40 {   // the new device answers within a poll (2 s); wait up to 40 s
                do {
                    if try s.linkAnonReview(linkId: id, code: c).isEmpty { try await Task.sleep(for: .seconds(1)); continue }
                    try s.linkApproveTyped(linkId: id, code: c)
                    return nil
                } catch let e {
                    let m = AppModel.message(e)
                    if m.contains("link_waiting") { try? await Task.sleep(for: .seconds(1)); continue }
                    return m
                }
            }
            return String(localized: "The other device did not answer. Check its screen and try again.")
        }.value
        if let outcome { error = outcome; return }
        step = .approved(r)
    }

    func deny(_ r: LinkRequest) async {
        guard !working else { return }
        working = true; error = nil
        defer { working = false }
        let s = app.session, id = r.linkId
        do { try await Task.detached { try s.linkDeny(linkId: id) }.value; step = .denied(r) }
        catch let e { error = AppModel.message(e) }
    }
}
