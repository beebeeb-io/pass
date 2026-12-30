import BeebeebContinue
import Foundation
import LocalAuthentication
import os
import Security

/// What Pass leaves for our other apps on this iPhone, so that they can continue with its account (`ContinueDoor`). Core makes it
/// (`PassSession.sharedCard`), the kit stores it. The app only, never AutoFill. Not `SharedCard`: that is the name of core's record.
enum SharedCardKeeper {
    /// One job at a time, in order: a card never comes back after a sign-out.
    private static let queue = DispatchQueue(label: "io.beebeeb.pass.shared-card", qos: .utility)
    /// The session whose card stood there at `at`. Only used on `queue`.
    private static weak var keptFor: PassSession?
    private static var keptAt = Date.distantPast
    /// Every load of the vault list asks; the server is asked again only after this time (another email address).
    private static let fresh: TimeInterval = 600
    /// Goes up with every `withdraw`: a `keep` that was asked for before it leaves no card, also when another account is in by then.
    private static let withdrawals = OSAllocatedUnfairLock(initialState: 0)

    /// Leaves the account of an open session, or leaves the card alone when it is still about exactly this. An error does nothing:
    /// the next load tries again.
    static func keep(session: PassSession) {
        let asked = withdrawals.withLock { $0 }
        queue.async {
            if keptFor === session, abs(keptAt.timeIntervalSinceNow) < fresh { return }
            // Without a passcode no card can be stored: the server and the key are left alone.
            guard mayStay(asked), LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil),
                  var card = try? session.sharedCard() else { return }
            defer { KeyStore.wipe(&card.secret); KeyStore.wipe(&card.seal) }
            let origin = AppModel.apiBase, id = card.userId, email = card.email, token = card.token
            func isKept() -> Bool {
                ContinueDoor.isKept(apiOrigin: origin, userId: id, email: email, personName: nil, name: "Pass", token: token)
            }
            guard mayStay(asked) else { return }   // signed out while the server answered
            if !isKept() {
                ContinueDoor.keep(name: "Pass", apiOrigin: origin, userId: id, email: email, personName: nil, token: token,
                                  secret: card.secret, seal: card.seal)
                // A sign-out during the write counts too: its own `withdraw` can have come just before the card.
                guard mayStay(asked) else { ContinueDoor.withdraw(); return }
                guard isKept() else { return }   // the iPhone is locked
            }
            if !ContinueDoor.hasSession(token: token) {
                guard let session = session.sharedCardSession() else { return }
                ContinueDoor.note(session: session, token: token)
            }
            keptFor = session; keptAt = Date()
        }
    }

    /// Takes it away: at once, and once more behind a `keep` that is still running.
    static func withdraw() {
        withdrawals.withLock { $0 += 1 }   // first: a `keep` that writes right now sees it and takes its card back
        ContinueDoor.withdraw()
        queue.async { keptFor = nil; ContinueDoor.withdraw() }
    }

    /// No `withdraw` since `asked`, and an account with a session is kept here. A card opens with Face ID or the passcode, so there is
    /// none for somebody who opens Pass only with the password.
    private static func mayStay(_ asked: Int) -> Bool {
        let now = withdrawals.withLock { $0 }, k = KeyStore()
        return now == asked && k.hasAccount && !k.sessionEnded && k.opensWithDevice
    }
}

/// "Sign out of all Beebeeb apps" (PI-A57a; Signout-all scope 2026-11-29 (b)): this iPhone only, never logout-all, and only the
/// apps that are signed in to Pass's own account. Pass's own session ends in `app.signOut()`, after this.
enum DeviceSignOut {
    /// Why it stopped. Pass itself stays signed in then.
    enum Stopped: Error {
        case ended, noAnswer, openFirst(String), notEnded(String)
        var text: String {
            switch self {
            case .ended: return String(localized: "You were signed out of Pass. Sign in again first, or sign out in each app.")
            case .noAnswer: return String(localized: "Nothing was signed out. Check your connection, then try again.")
            case .openFirst(let app): return String(localized: "Nothing was signed out. Open \(app) once, then try again.", comment: "The value is the name of another Beebeeb app")
            case .notEnded(let app): return String(localized: "\(app) could not be signed out, so Pass stays signed in. Check your connection, then try again.", comment: "The value is the name of another Beebeeb app")
            }
        }
    }

    /// Throws `Stopped` when an app could not be signed out: Pass stops there and stays signed in.
    static func endOthers(session: PassSession) async throws {
        guard let base = URL(string: AppModel.apiBase) else { return }
        guard let me = await ownUserId(session) else {
            // No answer. Without another app here there is nothing to end.
            if ContinueDoor.find(apiOrigin: AppModel.apiBase) == nil, DriveKeychain.detect(passApiBase: base) == nil { return }
            throw KeyStore().sessionEnded ? Stopped.ended : Stopped.noAnswer
        }
        let others = ContinueDoor.others(apiOrigin: AppModel.apiBase, userId: me)
        // Before the first one is ended: "Nothing was signed out" is true then.
        if let new = others.first(where: { $0.session == nil }) { throw Stopped.openFirst(new.who.holderName) }
        for (who, id) in others {
            guard let id else { continue }
            do {
                try await Task.detached {
                    do { try session.revokeSession(id: id) }
                    catch where "\(error)".contains("http 404") {}   // that session was already ended
                }.value
            } catch { throw Stopped.notEnded(who.holderName) }
            ContinueDoor.remove(who)
        }
        if let acct = DriveKeychain.detect(passApiBase: base), acct.userId.caseInsensitiveCompare(me) == .orderedSame {
            do { try await endDrive(acct) } catch { throw Stopped.notEnded("Drive") }
        }
    }

    /// The account of this session, from the server.
    private static func ownUserId(_ session: PassSession) async -> String? {
        await Task.detached { () -> String? in
            guard var card = try? session.sharedCard() else { return nil }
            KeyStore.wipe(&card.secret); KeyStore.wipe(&card.seal)
            return card.userId
        }.value
    }

    /// The Drive from before the shared cards: its token is logged out on the server (the same POST /v1/auth/logout Pass uses for
    /// itself) and then removed from the group. Drive's keys and data are not touched.
    private static func endDrive(_ acct: DriveAccount) async throws {
        let f = URLSessionFetch(base: acct.apiBase.absoluteString), token = acct.token
        let status = try await Task.detached {
            try f.request(method: "POST", path: "/v1/auth/logout", body: nil, token: token).status
        }.value
        // 401: that session was already ended.
        guard (200...299).contains(status) || status == 401 else { throw FetchError.Network(message: "sign out: http \(status)") }
        let q: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: DriveKeychain.stringsService,
            kSecAttrAccount: DriveKeychain.tokenAccount, kSecAttrAccessGroup: DriveKeychain.group,
        ]
        SecItemDelete(q as CFDictionary)
    }
}
