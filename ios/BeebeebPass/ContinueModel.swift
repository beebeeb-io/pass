import BeebeebContinue
import Foundation
import UIKit

/// "Continue as <email>" card (PI-A02). `faceID` false = the button reads "Continue" and the system shows the passcode sheet.
struct DriveCard: Equatable {
    let email: String
    let initial: String
    let faceID: Bool
    /// The app that is signed in, as the person knows it.
    let app: String
    let userId: String
    /// What that app left for the others; nil = a Drive from before those cards (`DriveKeychain`).
    let holder: ContinueAccount?
    /// The person's name, when the other app left it.
    var person: String? {
        let n = holder?.personName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return n.isEmpty ? nil : n
    }
}

/// `failed` = the face or the passcode was not recognized, nothing else.
enum ContinueState: Equatable {
    case idle, prompting, working, failed, cancelled, offline, notEnabled
    case gone, notOffered, notProven, suspended, deleted, wentWrong, tooOften

    /// What the refusal of `continueAs` means here.
    static func refused(_ e: Error) -> ContinueState {
        let raw = "\(e)".lowercased()
        let codes: [(String, ContinueState)] = [
            ("host_signed_out", .gone), ("app_session_off", .notOffered), ("product_off", .notOffered), ("caller_not_proven", .notProven),
            ("account_suspended", .suspended), ("account_deleted", .deleted), ("rate_limited", .tooOften),
            ("offline", .offline), ("network", .offline),
        ]
        return codes.first { raw.contains($0.0) }?.1 ?? .wentWrong
    }

    /// What the kit's question ended in, when it gave nothing.
    static func unopened(_ e: Error) -> ContinueState {
        switch e {
        case ContinueDoorError.cancelled, is CancellationError: return .cancelled
        case ContinueDoorError.notConfirmed: return .failed
        case ContinueDoorError.gone: return .gone
        case ContinueDoorError.older: return .notOffered
        default: return .wentWrong
        }
    }
}

/// The session of the other app and what opens the account: the seal and its secret, or (no seal) the plain key of an older Drive.
struct ContinueOpened {
    let token: String
    let seal: Data?
    /// Wiped after the call.
    let secret: SecretBox
    var key: HostKey { seal.map { .sealed(seal: $0, secret: secret.data) } ?? .plain(masterKey: secret.data) }
}

/// The outside calls of the Continue flow. Production uses `.live`; tests inject fakes (never the real bodies).
struct ContinueSeam {
    /// The newest card another app left. No prompt.
    var find: () -> ContinueAccount?
    /// (card, reason): asks the person once. Throws a `ContinueDoorError`.
    var open: (ContinueAccount, String) async throws -> ContinueOpened
    var remove: (ContinueAccount) -> Void
    /// Whether the server lets this account continue in another app.
    var isOn: (String) async -> Bool
    var detect: (URL) -> DriveAccount?
    var email: (DriveAccount) async throws -> String
    var unwrap: (String) async -> DriveKeyResult
    /// (session, host api base, account id, what was opened, device name). Live: a one-off fetch for the host side.
    var continueCall: (PassSession, String, String, ContinueOpened, String) async throws -> ContinueResult
    var faceIDAvailable: () -> Bool
    /// nil = the real keychain writes of AppModel; tests pass a recorder.
    var persist: ((PassSession, String) throws -> Void)?
    /// nil = loadPeers + loadVaults; tests skip the vault open.
    var openVault: (() async -> Void)?
    /// nil = the revoke `signOut` uses (POST /v1/auth/logout with the session's token, best effort); tests count calls.
    var revoke: (() async -> Void)? = nil

    static let live = ContinueSeam(
        find: { ContinueDoor.find(apiOrigin: AppModel.apiBase) },
        open: { who, reason in
            let s = try await ContinueDoor.open(who, apiOrigin: AppModel.apiBase, reason: reason)
            return ContinueOpened(token: s.token, seal: s.seal, secret: SecretBox(s.secret))
        },
        remove: { ContinueDoor.remove($0) },
        isOn: { id in
            let f = URLSessionFetch(base: AppModel.apiBase)
            return await Task.detached { continueIsOn(hostFetch: f, accountId: id) }.value
        },
        detect: { DriveKeychain.detect(passApiBase: $0) },
        email: { acct in
            let f = URLSessionFetch(base: acct.apiBase.absoluteString), t = acct.token
            return try await Task.detached { try driveAccountEmail(hostFetch: f, hostToken: t) }.value
        },
        unwrap: { await DriveKeychain.unwrapMasterKey(reason: $0) },
        continueCall: { s, base, account, opened, device in
            let f = URLSessionFetch(base: base), token = opened.token, seal = opened.seal, secret = opened.secret
            return try await Task.detached {
                let key = ContinueOpened(token: token, seal: seal, secret: secret).key
                return try s.continueAs(hostFetch: f, hostToken: token, accountId: account, key: key, deviceName: device)
            }.value
        },
        faceIDAvailable: { KeyStore.biometryAvailable },
        persist: nil, openVault: nil)
}

extension AppModel {
    // The codes of the Continue call become a ContinueState (`refused`); ContinueAsViews.swift shows each state with its localised text.

    /// No prompt. Sets or clears the card; on a first launch (no Pass account) opens the sign-in with the card, once.
    /// Not while a try runs: the app becomes active again right after the face question.
    func detectAccount() async {
        guard continueState != .prompting, continueState != .working, stage == .signedOut, !store.hasAccount || store.sessionEnded,
              let base = URL(string: Self.apiBase) else { return }
        let found = await accountCard(base)
        guard continueState != .prompting, continueState != .working, stage == .signedOut else { return }   // pressed or signed in meanwhile
        driveCard = found
        if found != nil, !openedWithCard { openedWithCard = true; showSignIn = true }
    }

    /// The card of another app, else a Drive from before those cards; only when the server lets that account continue.
    private func accountCard(_ base: URL) async -> DriveCard? {
        let email: String, app: String, userId: String, holder = seam.find()
        if let holder {
            (email, app, userId) = (holder.email, holder.holderName, holder.userId)
        } else {
            guard let acct = seam.detect(base), let mail = try? await seam.email(acct) else { return nil }
            (email, app, userId) = (mail, "Drive", acct.userId)
        }
        guard !email.isEmpty, await seam.isOn(userId) else { return nil }
        return DriveCard(email: email, initial: String(email.prefix(1)).uppercased(), faceID: seam.faceIDAvailable(), app: app, userId: userId, holder: holder)
    }

    /// Signs Pass in to the account on the card the person sees; that card is read once, here.
    func continueAccount() async {
        guard continueState != .prompting, continueState != .working, let base = URL(string: Self.apiBase),
              let card = continueState == .idle ? driveCard : continuing ?? driveCard else { return }
        var hostBase = Self.apiBase, driveToken = ""
        if card.holder == nil {
            // The older form has no account of its own to ask for: it must still be the one of the card.
            guard let acct = seam.detect(base), acct.userId == card.userId else {
                if driveCard == card { driveCard = nil }
                continueState = .idle; return
            }
            hostBase = acct.apiBase.absoluteString; driveToken = acct.token
        }
        // A sign-in or a lock that still runs holds the present session: it ends there, and every try has a session of its own.
        // Not only when `busy`: that is false again while a sign-in still looks for the key.
        dropRunningSignIn()
        password = ""; copyPassword = nil
        error = nil
        continuing = card
        continueTry += 1
        let turn = continueTry
        continueState = .prompting
        let opened: ContinueOpened
        if let holder = card.holder {
            do {
                opened = try await seam.open(holder, String(localized: "Sign in to Beebeeb Pass as \(card.email)", comment: "Reason shown in the system Face ID or passcode sheet; the value is an email address"))
            } catch { stopContinuing(card, .unopened(error), turn); return }
        } else {
            switch await seam.unwrap(String(localized: "Continue to Pass", comment: "Reason shown in the system Face ID or passcode sheet")) {
            case .key(var k):
                opened = ContinueOpened(token: driveToken, seal: nil, secret: SecretBox(Data(k)))
                k.withUnsafeMutableBytes { _ = memset_s($0.baseAddress, $0.count, 0, $0.count) }   // from here on the box holds the key
            case .cancelled: stopContinuing(card, .cancelled, turn); return
            case .failed: stopContinuing(card, .failed, turn); return
            case .unavailable: stopContinuing(card, .wentWrong, turn); return
            }
        }
        guard continueTry == turn, continueState == .prompting else { opened.secret.wipe(); return }   // gone back meanwhile
        continueState = .working
        let s = session, device = UIDevice.current.name
        let result: Result<ContinueResult, Error>
        do { result = .success(try await seam.continueCall(s, hostBase, card.userId, opened, device)) }
        catch { result = .failure(error) }
        opened.secret.wipe()   // the key does not stay in memory
        guard session === s else { return }   // gone back meanwhile: `cancelContinue` ends it, and nothing is kept here
        switch result {
        case .failure(let e): endRefused(); stopContinuing(card, .refused(e), turn)
        case .success(.notEnabled): endRefused(); continueState = .notEnabled
        case .success(.signedIn):
            do {
                if let p = seam.persist { try p(s, card.email) }
                else { try persistLinked(s, email: card.email) }
            } catch {
                // Nothing holds the new session. This iPhone first, the server last: that can take 30 s and the person may go on.
                s.signOut()
                store.wipeFailedSignIn()   // a half-written linked account does not stay in the keychain
                continueState = .wentWrong
                if let r = seam.revoke { await r() } else { endRefused() }
                return
            }
            email = card.email
            continueState = .idle; driveCard = nil; showSignIn = false
            stage = .unlocked      // no Face ID offer after Continue
            if let open = seam.openVault { await open() } else { loadPeers(); await loadVaults(); ensureKeyEntryLater(s) }
        }
    }

    /// Ends at the server the new session that is not kept here, when the own fetch has its token. Nobody waits for it; one that had
    /// already ended there stays as it is.
    private func endRefused() {
        let f = appFetch
        guard let t = f.takeToken() else { return }
        let bg = BackgroundWork.begin("pass-continue-refused")
        Task.detached {
            f.revoke(token: t)
            await MainActor.run { BackgroundWork.end(bg) }
        }
    }

    /// Try number `turn` ended without a sign-in. An app that is not signed in any more loses its card. The page changes only when it is
    /// still about this try: not when the person went back, or began another one.
    private func stopContinuing(_ card: DriveCard, _ state: ContinueState, _ turn: Int) {
        if state == .gone {
            if let holder = card.holder { seam.remove(holder) }
            if driveCard == card { driveCard = nil }
        }
        if turn == continueTry, continueState == .prompting || continueState == .working { continueState = state }
    }

    /// PI-A04d "Use offline": leave the Continue card and sign-in, open the offline setup.
    func continueUseOffline() { continueState = .idle; showSignIn = false; startLocalSetup() }

    /// Back to the sign-in. A call that still runs ends on its own session, at the server too, and its answer opens nothing.
    func cancelContinue() {
        if continueState == .working { dropRunningSignIn() }
        let again = continueState == .gone
        continueState = .idle
        if again { Task { await detectAccount() } }   // yet another app of ours may be signed in
    }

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
        guard let ahead = await unlockSession({ try open(s) }) else {
            if session === s { await openAfterRefusal(open) }
            return
        }
        guard session === s else { return }   // signed out while it opened
        stage = .unlocked
        await loadVaults(ahead: ahead)
        ensureKeyEntryLater(s)   // as the other two unlocks of an account
    }
}
