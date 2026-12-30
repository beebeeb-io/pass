import Foundation
import Security

/// One generic password of this module: on this device only, never in a backup or in iCloud, readable after the first unlock. The account kit
/// has one like it for everything else; this module stands on its own, so that an app can use it without the kit.
struct ContinueItem: Sendable {
    enum Read {
        case found(Data)
        case nothing
        /// The device was not unlocked since it started. Ask again later.
        case later
        case refused(OSStatus)
    }

    let service: String
    let account: String
    /// Nil: the first group of the entitlements.
    var group: String?

    private var query: [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecUseDataProtectionKeychain as String: true,
        ]
        if let group { query[kSecAttrAccessGroup as String] = group }
        return query
    }

    func read() -> Read {
        var question = query
        question[kSecReturnData as String] = true
        question[kSecMatchLimit as String] = kSecMatchLimitOne
        var answer: AnyObject?
        switch SecItemCopyMatching(question as CFDictionary, &answer) {
        case errSecSuccess: return (answer as? Data).map(Read.found) ?? .refused(errSecDecode)
        case errSecItemNotFound: return .nothing
        case errSecInteractionNotAllowed: return .later
        case let status: return .refused(status)
        }
    }

    /// Replaces in one step: a crash leaves the old value or the new one, never none.
    func write(_ value: Data) throws {
        let new: [String: Any] = [
            kSecValueData as String: value,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        var status = SecItemUpdate(query as CFDictionary, new as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query.merging(new) { $1 } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw ContinueDoorError.store }
    }

    /// True when it is gone.
    @discardableResult func delete() -> Bool {
        let status = SecItemDelete(query as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }
}
