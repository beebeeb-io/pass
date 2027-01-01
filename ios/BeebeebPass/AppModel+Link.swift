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
    /// The vault list kept on this iPhone opens with this session's key: it is the same account.
    nonisolated static func opensKeptRows(_ s: PassSession) -> Bool {
        VaultRowsCache.load(into: s)
        return VaultRowsCache.rows()?.first.map { ((try? s.wrappedVaultKey(vaultId: $0.id)) ?? nil) != nil } ?? false
    }

    // MARK: sign in with another device (PI-A07..A10)

    /// The server starts a link only for a signed-in session: password sign-in first, then the QR.
    func signInViaDevice(email: String, password: String) async {
        let s = session
        guard let r = await run({ try s.signIn(email: email, password: password) }), session === s else { return }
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
              let size = o["size"] as? Int, let code = o["code"] as? String, session === s else { return }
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
        let s = session, why = error   // the reason it ended stays on the page: `run` clears it
        _ = await run({ s.linkCancel(linkId: id); return true })
        guard link?.id == id else { return }
        link?.phase = phase
        error = why
    }

    private func finishLink(_ id: String) async {
        if link?.anon == true { await finishLinkDevice(id); return }
        let s = session, pw = password, device = store.deviceId
        let ok: (Data, Data, Bool)? = await run {
            let sealed = try s.linkFinish(linkId: id, password: pw)
            return (sealed, try s.sealSession(deviceId: device), Self.opensKeptRows(s))
        }
        guard !Task.isCancelled, session === s else { return }   // gone back meanwhile: `leaveLink` ends the sign-in, nothing is kept here
        guard let (sealed, sealedSession, same) = ok else { await endLink(id, .expired); return }
        store.save(sealed: sealed, session: sealedSession, email: email, keyProved: same)
        ensureKeyEntryLater(s)   // account fields only: the words are not on this device
        copyPassword = (s, pw)
        link?.phase = .approved
    }

    /// Anonymous link, approved: adopts the minted session and the key (core), then keeps both behind this
    /// device's Face ID / passcode secret, the same slot a Drive-linked account uses. No password exists.
    private func finishLinkDevice(_ id: String) async {
        let s = session, st = store
        var throwaway = Data(count: 32)   // core seals once under this; the stored blob is made right after, under the keychain secret
        _ = throwaway.withUnsafeMutableBytes { SecRandomCopyBytes(kSecRandomDefault, 32, $0.baseAddress!) }
        let joined: Bool? = await run { _ = try s.linkFinishDevice(linkId: id, deviceSecret: throwaway); return true }
        throwaway.resetBytes(in: 0..<throwaway.count)
        guard !Task.isCancelled, session === s else { return }   // gone back meanwhile: `leaveLink` ends the sign-in, nothing is kept here
        var kept = false
        if joined != nil { do { try persistLinked(s, email: ""); kept = true } catch { failed(error) } }
        guard kept else {
            // The session was adopted but the keychain write failed: nothing may stay signed in that this device cannot reopen.
            let f = fetch, why = error
            st.wipeFailedSignIn()
            _ = await run({ f.revoke(); s.signOut(); return true })
            if link?.id == id { error = why }
            await endLink(id, .expired)
            return
        }
        email = ""   // as stored: not known here, and a kept account's address may be another account's
        ensureKeyEntryLater(s)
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
        if anon { link = nil; error = nil; dropRunningSignIn(); return }   // an approval that came just now is ended too
        await signOut()
    }

    /// PI-K50: "Set up this device" after email + password. The words are proved against the account
    /// (c3 `proveMasterKey`) before anything is opened or stored; wrong words show K51 and store nothing.
    func finishWithPhrase(_ phrase: String) async {
        let s = session, pw = password, device = store.deviceId
        let words = phrase.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            .split(whereSeparator: { $0.isWhitespace }).map(String.init)
        enum Outcome: Sendable { case wrong, done(Data, Data, Bool) }
        let r: Outcome? = await run {
            // No proveMasterKey here: it starts a real account recovery (mail, push, 3/h). The unlock proves the words itself.
            do { try s.unlockWithRecoveryPhrase(phrase: words.joined(separator: " ")) }
            catch PassFfiError.MasterKeyMismatch { return .wrong }
            catch let e where Self.isWrongWords(e) { return .wrong }
            return .done(try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device), Self.opensKeptRows(s))
        }
        guard session === s else { return }   // gone back meanwhile: nothing is kept, and it is not that screen's error
        switch r {
        case .none: return
        case .some(.wrong): wrongWords = true; error = Self.wrongWordsCopy; return
        case .some(.done(let sealed, let sealedSession, let same)):
            wrongWords = false
            store.save(sealed: sealed, session: sealedSession, email: email, keyProved: same)
            ensureKeyEntryLater(s, words: words.joined(separator: " "))   // the typed words proved themselves in the unlock
            copyPassword = (s, pw)
            password = ""
            unlockSignIn = nil; unlockChecking = false
            biometryAvailable = KeyStore.biometryAvailable
            stage = .faceIdOffer
        }
    }

    nonisolated static func isWrongWords(_ e: Error) -> Bool {
        let raw: String
        if case PassFfiError.Failed(let m) = e { raw = m } else { raw = "\(e)" }
        return raw.contains("wrong_words") || raw.contains("wrong_phrase") || raw.contains("invalid recovery phrase")
    }

    static var wrongWordsCopy: String { String(localized: "These words don't match your master key", comment: "K51 banner title") }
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

/// `linkAnonReview`'s answer: `{device_name, short_code}`.
struct AnonReviewed: Equatable {
    let deviceName: String, shortCode: String
    static func parse(_ j: String) -> AnonReviewed? {
        guard let o = (try? JSONSerialization.jsonObject(with: Data(j.utf8))) as? [String: Any],
              let n = o["device_name"] as? String, let c = o["short_code"] as? String, !c.isEmpty else { return nil }
        return AnonReviewed(deviceName: n, shortCode: c)
    }
    /// "123456" as "123 456" for reading aloud.
    var spaced: String { shortCode.count == 6 ? String(shortCode.prefix(3)) + " " + String(shortCode.suffix(3)) : shortCode }
}

@MainActor
final class ApproveModel: ObservableObject {
    enum Step: Equatable { case find, review(LinkRequest), approved(LinkRequest), denied(LinkRequest), expired }
    @Published var step: Step = .find
    @Published var working = false
    @Published var error: String?
    @Published var pending: [LinkRequest] = []
    /// The new device's name and the short code derived from the PAKE transcript, once the typed code was answered.
    /// The approver compares it with the one on the other screen before Approve.
    @Published var reviewed: AnonReviewed?
    private let app: AppModel
    init(app: AppModel) { self.app = app }

    /// The QR text the camera read, or the pairing code the user typed. A miss is always the server's one 404.
    func find(scanned: String? = nil, pairing: String? = nil) async {
        guard !working else { return }
        working = true; error = nil
        defer { working = false }
        let s = app.session
        let j: String
        do {
            j = try await Task.detached { () -> String in
                if let q = scanned { return try s.linkLookupBySession(scanned: q) }
                return try s.linkLookupByCode(pairingCode: pairing ?? "")
            }.value
        } catch let e {
            error = Self.findError(e)
            return
        }
        guard let r = LinkRequest.parse(j) else { error = Self.noMatchCopy; return }
        step = r.expired ? .expired : .review(r)
    }

    nonisolated static var noMatchCopy: String { String(localized: "No sign-in request matches that. Check the code, or ask the other device for a new one.") }

    /// Only the server's 404 means "no match". A 403 is this session not being key-proven; anything else is its own error.
    nonisolated static func findError(_ e: Error) -> String {
        let raw: String
        if case PassFfiError.Failed(let m) = e { raw = m } else if case FetchError.Network(let m) = e { raw = m } else { raw = "\(e)" }
        if raw.contains("key_binding_missing") || raw.contains("403") || raw.contains("forbidden") || raw.contains("not_proven") {
            return String(localized: "You can't sign in a new device from here yet. Sign in with your password once on this device, then try again.")
        }
        if raw.contains("404") || raw.contains("not_found") { return noMatchCopy }
        return AppModel.message(e)
    }

    /// The approving code is wrong: the other device shows a different one.
    nonisolated static func approveError(_ raw: String) -> String {
        if raw.contains("confirmation_failed") { return String(localized: "That code doesn't match the one on the other device. Check it and try again.") }
        if raw.contains("link_waiting") { return String(localized: "The other device did not answer. Check its screen and try again.") }
        return raw
    }

    /// Requests this account already claimed and nobody approved (the notification path).
    func loadPending() async {
        let s = app.session
        let j = try? await Task.detached { try s.linkPending() }.value
        pending = (j.map(LinkRequest.parseList) ?? []).filter { !$0.expired }
    }

    /// Answers the typed code and waits for the new device; fills `reviewed` with its name and short code.
    /// A wrong code ends the link (core denies it), shown as the usual mismatch line.
    func checkCode(_ r: LinkRequest, code: String) async {
        guard !working else { return }
        working = true; error = nil; reviewed = nil
        defer { working = false }
        let s = app.session, id = r.linkId, c = code.trimmingCharacters(in: .whitespaces)
        let outcome: Result<AnonReviewed, Failure> = await Task.detached { () -> Result<AnonReviewed, Failure> in
            for _ in 0..<40 {
                do {
                    let j = try s.linkAnonReview(linkId: id, code: c)
                    if j.isEmpty { try? await Task.sleep(for: .seconds(1)); continue }
                    if let v = AnonReviewed.parse(j) { return .success(v) }
                    return .failure(Failure(text: String(localized: "The other device did not answer. Check its screen and try again.")))
                } catch let e {
                    // The raw core error first: a wrong code is "confirmation_failed", which message() would turn into generic copy.
                    let raw: String
                    if case PassFfiError.Failed(let r) = e { raw = r } else { raw = "\(e)" }
                    if raw.contains("confirmation_failed") { return .failure(Failure(text: "confirmation_failed")) }
                    let m = AppModel.message(e)
                    if m.contains("link_waiting") || raw.contains("link_waiting") { try? await Task.sleep(for: .seconds(1)); continue }
                    return .failure(Failure(text: m))
                }
            }
            return .failure(Failure(text: String(localized: "The other device did not answer. Check its screen and try again.")))
        }.value
        switch outcome {
        case .success(let v): reviewed = v
        case .failure(let f): error = Self.approveError(f.text)
        }
    }
    struct Failure: Error { let text: String }

    /// The view asks the account password first (identity gate, core stepUp; never Face ID or the iPhone passcode:
    /// this hands the account key to another device). Then the typed code is answered and the key goes over,
    /// encrypted for that device.
    func approve(_ r: LinkRequest, code: String) async {
        guard !working else { return }
        working = true; error = nil
        defer { working = false }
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
        if let outcome { error = Self.approveError(outcome); return }
        step = .approved(r)
    }

    func deny(_ r: LinkRequest) async {
        guard !working else { return }
        reviewed = nil
        working = true; error = nil
        defer { working = false }
        let s = app.session, id = r.linkId
        do { try await Task.detached { try s.linkDeny(linkId: id) }.value; step = .denied(r) }
        catch let e { error = AppModel.message(e) }
    }
}
