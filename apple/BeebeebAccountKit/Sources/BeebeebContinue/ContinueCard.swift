import CryptoKit
import Foundation
import LocalAuthentication

// "Continue as" for an app with an account code of its own: it leaves a card for our other apps on this device, and finds theirs. Nothing here
// knows core or asks a server; the app does both. The items are the ones the account kit uses too.

/// Another app of ours that is signed in on this device.
public struct ContinueAccount: Sendable, Equatable {
    /// The app's bundle id.
    public let holder: String
    public let holderName: String
    public let userId: String
    public let email: String
    public let personName: String?
    /// Which card this was read from. An app that signs in again leaves a new one.
    public let stamp: UUID

    init(_ card: Card) {
        holder = card.app; holderName = card.name; userId = card.userId; email = card.email; personName = card.personName; stamp = card.stamp
    }
}

/// What opens the account: the holder's session, and the master key as core sealed it, beside the secret that opens the seal.
public struct ContinueSecret: Sendable, CustomStringConvertible, CustomReflectable {
    public let userId: String
    public let token: String
    public let secret: Data
    public let seal: Data

    public var description: String { "ContinueSecret(redacted)" }
    public var customMirror: Mirror { Mirror(self, unlabeledChildren: ["redacted"]) }
}

public enum ContinueDoorError: Error, Equatable {
    /// The person closed the question.
    case cancelled
    case notConfirmed
    /// The other app is not signed in to that account any more.
    case gone
    /// The other app is signed in, but what it left has no seal: there the person signs in once. Its card stays.
    case older
    /// The Keychain did not give it, or not in a form this version knows.
    case store
}

public enum ContinueDoor {
    // MARK: This app is signed in

    /// Leaves the session and the sealed key for our other apps, in place of what was there. After signing in, and for a new token, name or
    /// email. Asks nobody anything. When it can't be stored (a locked device, no passcode, no shared group) there is no card of this app.
    /// `seal`: from core, for `secret` and the account id in lower case.
    public static func keep(name: String, apiOrigin: String, userId: String, email: String, personName: String?, token: String, secret: Data,
                            seal: Data) {
        guard let origin = Shelf.origin(apiOrigin) else { return withdraw() }
        let userId = userId.lowercased()
        let card = Card(name: name, origin: origin, userId: userId, email: email, personName: personName, token: token)
        _ = Shelf.put(card, Handover(userId: userId, origin: origin, token: token, key: .init(secret: secret, seal: seal, blob: nil)))
    }

    /// Whether the card of this app is still about exactly this, with something behind it. If not: `keep` again.
    public static func isKept(apiOrigin: String, userId: String, email: String, personName: String?, name: String, token: String) -> Bool {
        guard let origin = Shelf.origin(apiOrigin) else { return false }
        return Shelf.kept(name: name, origin: origin, userId: userId.lowercased(), email: email, personName: personName, token: token) != nil
    }

    /// Whether the card of this app belongs to this token and has the id of its session.
    public static func hasSession(token: String) -> Bool {
        guard let card = Shelf.card(of: Shelf.thisApp) else { return false }
        return card.mark == Card.mark(token) && card.session != nil
    }

    /// Adds the id of the session, with which our other apps can end it. Only when the card of this app still belongs to this token.
    public static func note(session id: String, token: String) {
        guard let card = Shelf.card(of: Shelf.thisApp), card.mark == Card.mark(token) else { return }
        Shelf.note(session: id, on: card)
    }

    /// Takes away what this app left: at signing out, when the session ended and when the account is gone.
    public static func withdraw() { Shelf.remove(Shelf.thisApp) }

    // MARK: This app wants to sign in

    /// The newest card of another app with something behind it. Nil on a device that can't ask for a face, a finger or a passcode.
    public static func find(apiOrigin: String) -> ContinueAccount? {
        guard let origin = Shelf.origin(apiOrigin), LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else { return nil }
        return Shelf.newest(origin: origin).map(ContinueAccount.init)
    }

    /// Asks the person once, with `reason`, and gives what opens the account. Throws a `ContinueDoorError`, or `CancellationError` when the
    /// task was cancelled.
    public static func open(_ who: ContinueAccount, apiOrigin: String, reason: String) async throws -> ContinueSecret {
        guard let origin = Shelf.origin(apiOrigin) else { throw ContinueDoorError.gone }
        let handover: Handover
        do {
            handover = try await Shelf.open(who.holder, userId: who.userId, origin: origin, reason: reason).handover
        } catch is Shelf.Unreadable {
            throw ContinueDoorError.store
        }
        guard let seal = handover.key.seal else { throw ContinueDoorError.older }
        return ContinueSecret(userId: handover.userId, token: handover.token, secret: handover.key.secret, seal: seal)
    }

    /// Takes away the card of an app whose session the server refused. Not when that app has left a newer one.
    public static func remove(_ who: ContinueAccount) { Shelf.remove(who.holder, ifStill: who.stamp) }

    /// For "Sign out of all": the other apps that are signed in to this account, with the id of their session when it is known.
    public static func others(apiOrigin: String, userId: String) -> [(who: ContinueAccount, session: String?)] {
        guard let origin = Shelf.origin(apiOrigin) else { return [] }
        return Shelf.cards(origin: origin).filter { $0.app != Shelf.thisApp && $0.userId.lowercased() == userId.lowercased() }
            .map { (who: ContinueAccount($0), session: $0.session) }
    }
}

/// Who is signed in, for the card on the first screen. Our apps read what other versions wrote: only add fields, and only optional ones.
package struct Card: Codable, Sendable {
    /// The app's bundle id.
    package let app: String
    package let name: String
    let origin: String
    package let userId: String
    package let email: String
    package let personName: String?
    /// The id of the session, not the token.
    package var session: String?
    package let stamp: UUID
    let at: Date
    /// Tells which token lies beside it, and says nothing about the token.
    var mark: String?

    /// The card of this app.
    package init(name: String, origin: String, userId: String, email: String, personName: String?, token: String) {
        app = Shelf.thisApp; self.name = name; self.origin = origin; self.userId = userId; self.email = email; self.personName = personName
        session = nil; stamp = UUID(); at = Date(); mark = Card.mark(token)
    }

    static func mark(_ token: String) -> String { Data(SHA256.hash(data: Data(token.utf8)).prefix(8)).base64EncodedString() }
}

/// What opens the account. Never outside its own item.
package struct Handover: Codable, Sendable, CustomStringConvertible, CustomReflectable {
    package let userId: String
    let origin: String
    package let token: String
    package let key: Key

    /// The key of the account, sealed by core, beside the random secret that opens it. The names are those of the item the account kit stores.
    package struct Key: Codable, Sendable, CustomStringConvertible, CustomReflectable {
        package let secret: Data
        /// Nil in an item from before core had a seal for a device.
        package let seal: Data?
        /// Only in such an older item.
        package let blob: Data?

        package init(secret: Data, seal: Data?, blob: Data?) {
            self.secret = secret; self.seal = seal; self.blob = blob
        }

        package var description: String { "Key(redacted)" }
        package var customMirror: Mirror { Mirror(self, children: [:]) }
    }

    package init(userId: String, origin: String, token: String, key: Key) {
        self.userId = userId; self.origin = origin; self.token = token; self.key = key
    }

    package var description: String { "Handover(redacted)" }
    package var customMirror: Mirror { Mirror(self, children: [:]) }
}
