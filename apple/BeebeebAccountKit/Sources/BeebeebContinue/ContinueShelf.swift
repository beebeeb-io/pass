import Foundation
import LocalAuthentication
import os
import Security

/// The items in the shared group, one pair for each app.
package enum Shelf {
    private static let cardService = "io.beebeeb.account.offer"
    private static let secretService = "io.beebeeb.account.offer.secret"
    /// Two threads never write at once: what was withdrawn stays withdrawn.
    private static let order = NSLock()
    private static let knownGroup = OSAllocatedUnfairLock<String?>(initialState: nil)

    /// An extension answers with the app it belongs to.
    package static let thisApp: String = {
        var place = Bundle.main.bundleURL
        if place.pathExtension == "appex" {
            while place.pathExtension != "app", place.pathComponents.count > 1 { place.deleteLastPathComponent() }
        }
        return Bundle(url: place)?.bundleIdentifier ?? Bundle.main.bundleIdentifier ?? ""
    }()

    /// Our shared group with the prefix of the team this app is signed by. The prefix is read from an item of our own, because an app is not
    /// told what it is. Nil while the device is locked after a restart, and on a Mac without a group.
    package static var group: String? {
        if let known = knownGroup.withLock({ $0 }) { return known }
        let probe = ContinueItem(service: "io.beebeeb.account.group", account: "probe", group: nil)
        var found = groupOfProbe(probe)
        if found == nil {
            try? probe.write(Data([1]))
            found = groupOfProbe(probe)
        }
        guard let prefix = found?.split(separator: ".").first else { return nil }
        let group = "\(prefix).io.beebeeb.shared"
        knownGroup.withLock { $0 = group }
        return group
    }

    private static func groupOfProbe(_ probe: ContinueItem) -> String? {
        let question: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: probe.service,
            kSecAttrAccount as String: probe.account,
            kSecUseDataProtectionKeychain as String: true,
            kSecReturnAttributes as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var answer: AnyObject?
        guard SecItemCopyMatching(question as CFDictionary, &answer) == errSecSuccess else { return nil }
        return (answer as? [String: Any])?[kSecAttrAccessGroup as String] as? String
    }

    // MARK: Writing

    package enum Put { case done, locked, failed }

    /// Not `done`: nothing stands there now.
    package static func put(_ card: Card, _ handover: Handover) -> Put {
        guard !card.app.isEmpty, let group, let shown = try? JSONEncoder().encode(card), let secret = try? JSONEncoder().encode(handover)
        else { return .failed }
        return order.withLock {
            // Changing an item behind Face ID would ask for it; a new one in its place does not.
            clear(card.app, group)
            let status = add(secret, card.app, group)
            guard status == errSecSuccess else { return status == errSecInteractionNotAllowed ? .locked : .failed }
            do {
                try ContinueItem(service: cardService, account: card.app, group: group).write(shown)
                return .done
            } catch {
                clear(card.app, group)
                return .failed
            }
        }
    }

    private static func add(_ secret: Data, _ app: String, _ group: String) -> OSStatus {
        guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .userPresence, nil) else { return errSecParam }
        let item: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: secretService,
            kSecAttrAccount as String: app,
            kSecAttrAccessGroup as String: group,
            kSecUseDataProtectionKeychain as String: true,
            kSecAttrAccessControl as String: access,
            kSecValueData as String: secret,
        ]
        return SecItemAdd(item as CFDictionary, nil)
    }

    package static func note(session: String, on card: Card) {
        guard let group else { return }
        order.withLock {
            let item = ContinueItem(service: cardService, account: card.app, group: group)
            guard var now = read(item), now.stamp == card.stamp else { return }
            now.session = session
            if let data = try? JSONEncoder().encode(now) { try? item.write(data) }
        }
    }

    /// `stamp`: only when the app has not left something newer.
    package static func remove(_ app: String, ifStill stamp: UUID? = nil) {
        guard !app.isEmpty, let group else { return }
        order.withLock {
            if let stamp, let now = read(ContinueItem(service: cardService, account: app, group: group)), now.stamp != stamp { return }
            clear(app, group)
        }
    }

    private static func clear(_ app: String, _ group: String) {
        ContinueItem(service: secretService, account: app, group: group).delete()
        ContinueItem(service: cardService, account: app, group: group).delete()
    }

    // MARK: Reading

    /// Of every app of ours on this device, the newest first. Asks nobody anything.
    package static func cards(origin: String) -> [Card] {
        guard let group else { return [] }
        let question: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: cardService,
            kSecAttrAccessGroup as String: group,
            kSecUseDataProtectionKeychain as String: true,
            kSecReturnAttributes as String: true,
            kSecMatchLimit as String: kSecMatchLimitAll,
        ]
        var answer: AnyObject?
        guard SecItemCopyMatching(question as CFDictionary, &answer) == errSecSuccess, let found = answer as? [[String: Any]] else { return [] }
        return found.compactMap { $0[kSecAttrAccount as String] as? String }
            .compactMap { (app: String) -> Card? in
                guard let card = read(ContinueItem(service: cardService, account: app, group: group)), card.app == app else { return nil }
                return card
            }
            .filter { $0.origin == origin }
            .sorted { $0.at > $1.at }
    }

    /// What this app left, when it is still about exactly this session and there is something behind it.
    package static func kept(name: String, origin: String, userId: String, email: String, personName: String?, token: String) -> Card? {
        guard let card = Self.card(of: thisApp), card.origin == origin, card.userId == userId, card.email == email, card.personName == personName,
              card.name == name, card.mark == Card.mark(token), hasHandover(thisApp) else { return nil }
        return card
    }

    /// The newest card of another app with something behind it.
    package static func newest(origin: String) -> Card? {
        cards(origin: origin).first { $0.app != thisApp && hasHandover($0.app) }
    }

    static func card(of app: String) -> Card? {
        guard !app.isEmpty, let group else { return nil }
        return read(ContinueItem(service: cardService, account: app, group: group))
    }

    private static func read(_ item: ContinueItem) -> Card? {
        guard case .found(let data) = item.read() else { return nil }
        return try? JSONDecoder().decode(Card.self, from: data)
    }

    /// Whether there is something to continue with, without asking for it.
    static func hasHandover(_ app: String) -> Bool {
        guard let group else { return false }
        let silent = LAContext()
        silent.interactionNotAllowed = true
        var question = secretQuestion(app, group, silent)
        question[kSecReturnAttributes as String] = true
        let status = SecItemCopyMatching(question as CFDictionary, nil)
        return status == errSecSuccess || status == errSecInteractionNotAllowed
    }

    private static func handover(of app: String, _ context: LAContext) throws -> Handover {
        guard let group else { throw ContinueDoorError.store }
        var question = secretQuestion(app, group, context)
        question[kSecReturnData as String] = true
        var answer: AnyObject?
        switch SecItemCopyMatching(question as CFDictionary, &answer) {
        case errSecSuccess:
            guard let data = answer as? Data, let handover = try? JSONDecoder().decode(Handover.self, from: data) else {
                throw Unreadable()
            }
            return handover
        case errSecItemNotFound: throw ContinueDoorError.gone
        case errSecUserCanceled: throw ContinueDoorError.cancelled
        case errSecAuthFailed: throw ContinueDoorError.notConfirmed
        default: throw ContinueDoorError.store
        }
    }

    // MARK: Opening

    /// The item was read and is in no form this version knows.
    package struct Unreadable: Error {}

    /// The card as it stands there now and what opens its account, after one question to the person. `ContinueDoorError`, `Unreadable`, or
    /// `CancellationError` when the task was cancelled.
    package static func open(_ app: String, userId: String, origin: String, reason: String) async throws -> (card: Card, handover: Handover) {
        guard let card = cards(origin: origin).first(where: { $0.app == app && $0.userId == userId }) else { throw ContinueDoorError.gone }
        let context = try await confirmed(reason)
        defer { context.invalidate() }
        let handover = try Self.handover(of: card.app, context)
        // The person confirmed for the account that was shown. Another one may be signed in there by now.
        guard handover.userId == userId, handover.origin == origin else { throw ContinueDoorError.gone }
        return (card, handover)
    }

    /// One question to the person. What comes back opens the item without a second one.
    private static func confirmed(_ reason: String) async throws -> LAContext {
        let context = LAContext()
        do {
            let isProven = try await withTaskCancellationHandler {
                try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            } onCancel: {
                context.invalidate()
            }
            guard isProven else { throw ContinueDoorError.notConfirmed }
            return context
        } catch let error as ContinueDoorError {
            throw error
        } catch {
            if Task.isCancelled { throw CancellationError() }
            switch (error as? LAError)?.code {
            case .userCancel?, .appCancel?, .systemCancel?: throw ContinueDoorError.cancelled
            // Without a passcode Apple has removed the item.
            case .passcodeNotSet?: throw ContinueDoorError.gone
            default: throw ContinueDoorError.notConfirmed
            }
        }
    }

    private static func secretQuestion(_ app: String, _ group: String, _ context: LAContext) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: secretService,
            kSecAttrAccount as String: app,
            kSecAttrAccessGroup as String: group,
            kSecUseDataProtectionKeychain as String: true,
            kSecUseAuthenticationContext as String: context,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
    }

    /// Scheme, host and port: a test version never continues with an account of another server.
    package static func origin(_ address: String) -> String? {
        guard let url = URL(string: address), let scheme = url.scheme?.lowercased(), let host = url.host()?.lowercased() else { return nil }
        return "\(scheme)://\(host):\(url.port ?? (scheme == "http" ? 80 : 443))"
    }
}
