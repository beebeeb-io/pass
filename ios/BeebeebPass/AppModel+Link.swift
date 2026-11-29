import Foundation
import LocalAuthentication
import Security
import SwiftUI

enum LinkPhase: Equatable { case waiting, approved, denied, expired }
struct LinkInfo: Equatable {
    let id: String, qrPath: String, size: Int, code: String, deadline: Date
    var phase: LinkPhase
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
}
