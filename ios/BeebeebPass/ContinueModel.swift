import Foundation
import UIKit

/// "Continue as <email>" card (PI-A02). `faceID` false = the button reads "Continue" and the system shows the passcode sheet.
struct DriveCard: Equatable { let email: String; let initial: String; let faceID: Bool }

enum ContinueState: Equatable { case idle, prompting, working, failed, cancelled, offline, notEnabled }

/// The outside calls of the Continue flow. Production uses `.live`; tests inject fakes (never the real bodies).
struct ContinueSeam {
    var detect: (URL) -> DriveAccount?
    var email: (DriveAccount) async throws -> String
    var unwrap: (String) async -> DriveKeyResult
    /// (session, Drive api base, Drive token, master key, device name). Live: a one-off fetch for the host side.
    var continueCall: (PassSession, String, String, Data, String) async throws -> ContinueResult
    var faceIDAvailable: () -> Bool
    /// nil = the real keychain writes of AppModel; tests pass a recorder.
    var persist: ((PassSession, String) throws -> Void)?
    /// nil = loadPeers + loadVaults; tests skip the vault open.
    var openVault: (() async -> Void)?
    /// nil = the revoke `signOut` uses (POST /v1/auth/logout with the session's token, best effort); tests count calls.
    var revoke: (() async -> Void)? = nil

    static let live = ContinueSeam(
        detect: { DriveKeychain.detect(passApiBase: $0) },
        email: { acct in
            let f = URLSessionFetch(base: acct.apiBase.absoluteString), t = acct.token
            return try await Task.detached { try driveAccountEmail(hostFetch: f, hostToken: t) }.value
        },
        unwrap: { await DriveKeychain.unwrapMasterKey(reason: $0) },
        continueCall: { s, base, token, key, device in
            let f = URLSessionFetch(base: base)
            return try await Task.detached { try s.continueAs(hostFetch: f, hostToken: token, masterKey: key, deviceName: device) }.value
        },
        faceIDAvailable: { KeyStore.biometryAvailable },
        persist: nil, openVault: nil)
}

extension AppModel {
    // The core codes of the Continue call (host_signed_out, caller_not_proven, app_session_off, offline, not enabled)
    // become a ContinueState below; ContinueAsViews.swift shows each state with its localised text.

    /// No prompt. Sets or clears the card; on a first launch (no Pass account) opens the sign-in with the card, once.
    func detectDrive() async {
        guard stage == .signedOut, !store.hasAccount || store.sessionEnded, let base = URL(string: Self.apiBase) else { return }
        guard let acct = seam.detect(base), let mail = try? await seam.email(acct), !mail.isEmpty else {
            driveCard = nil; return
        }
        driveCard = DriveCard(email: mail, initial: String(mail.prefix(1)).uppercased(), faceID: seam.faceIDAvailable())
        if !openedWithCard { openedWithCard = true; showSignIn = true }
    }

    func continueAsDrive() async {
        guard continueState != .prompting, continueState != .working, let base = URL(string: Self.apiBase),
              let acct = seam.detect(base) else { return }
        error = nil
        continueState = .prompting
        let key: [UInt8]
        switch await seam.unwrap(String(localized: "Continue to Pass", comment: "Reason shown in the system Face ID or passcode sheet")) {
        case .key(let k): key = k
        case .cancelled: continueState = .cancelled; return
        case .failed, .unavailable: continueState = .failed; return
        }
        var bytes = Data(key)
        continueState = .working
        let s = session, device = UIDevice.current.name
        let result: Result<ContinueResult, Error>
        do { result = .success(try await seam.continueCall(s, acct.apiBase.absoluteString, acct.token, bytes, device)) }
        catch { result = .failure(error) }
        bytes.resetBytes(in: 0..<bytes.count)   // the key does not stay in memory
        switch result {
        case .failure(let e):
            let raw = Self.message(e).lowercased() + " \(e)".lowercased()
            if raw.contains("host_signed_out") || raw.contains("caller_not_proven") || raw.contains("app_session_off") { driveCard = nil; continueState = .idle }
            else if raw.contains("offline") || raw.contains("network") { continueState = .offline }
            else { continueState = .failed }
        case .success(.notEnabled): continueState = .notEnabled
        case .success(.signedIn):
            do {
                if let p = seam.persist { try p(s, driveCard?.email ?? email) }
                else { try persistLinked(s, email: driveCard?.email ?? email) }
            } catch {
                // The server session is live but nothing holds it: end it, then forget it here too.
                if let r = seam.revoke { await r() } else { let f = appFetch; await Task.detached { f.revoke() }.value }
                s.signOut()
                store.wipeFailedSignIn()   // a half-written linked account does not stay in the keychain
                continueState = .failed; return
            }
            email = driveCard?.email ?? email
            continueState = .idle; driveCard = nil; showSignIn = false
            stage = .unlocked      // no Face ID offer after Continue
            if let open = seam.openVault { await open() } else { loadPeers(); await loadVaults(); ensureKeyEntryLater(s) }
        }
    }

    /// PI-A04d "Use offline": leave the Continue card and sign-in, open the offline setup.
    func continueUseOffline() { continueState = .idle; showSignIn = false; startLocalSetup() }

    func cancelContinue() { if continueState != .working { continueState = .idle } }

    var isLinked: Bool {
        #if DEBUG
        if debugStageName?.hasPrefix("linked-") ?? false { return true }
        #endif
        return store.signInKind == .drive
    }

    /// The lock screen's unlock for a Drive-linked account: the stored secret opens the sealed key.
    func unlockLinked() async {
        guard isLinked, !busy, let sealed = store.sealedLinked, let sealedSession = store.sealedSession else { return }
        let secret: SecretBox
        switch await store.linkedSecret(reason: String(localized: "Unlock Pass", comment: "Reason shown in the system Face ID or passcode sheet")) {
        case .secret(let s): secret = SecretBox(s)
        case .cancelled, .failed: faceIdFailed = true; return
        case .gone:
            await signOut(saying: String(localized: "Sign in again to open Pass", comment: "Notice on the sign-in screen: the Drive link is gone"))
            return
        }
        defer { secret.wipe() }
        faceIdFailed = false
        let s = session, device = store.deviceId, st = store
        let open: @Sendable (PassSession) throws -> Void = { try st.unlockWithSecret($0, slot: .linked, sealed: sealed, secret: secret.data, sealedSession: sealedSession, deviceId: device) }
        let opened: Bool? = await run { try open(s); return true }
        guard session === s else { return }   // signed out while it opened
        guard opened != nil else { await openAfterRefusal(open); return }
        stage = .unlocked
        loadPeers()
        await loadVaults()
        ensureKeyEntryLater(s)   // as the other two unlocks of an account
    }
}
