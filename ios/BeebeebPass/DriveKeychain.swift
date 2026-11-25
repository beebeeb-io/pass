import Foundation

// Read-only view of the Beebeeb Drive account kept in the shared keychain group.
// SOURCE OF TRUTH for every constant below: Drive's
// repos/mobile/modules/beebeeb-crypto/ios/Shared/BeebeebKeychainCore.swift (Drive lead owns it).
// Pass never adds, updates or deletes anything in this group. Wave-0 stub: task 02 fills the bodies.

struct DriveAccount { let token: String; let apiBase: URL; let userId: String }

enum DriveKeyResult { case key([UInt8]), cancelled, failed, unavailable }

enum DriveKeychain {
    static let group = "R8352WDJJR.io.beebeeb.shared"
    static let seKeyTag = "io.beebeeb.sekey"                       // kSecClassKey, Secure Enclave token
    static let wrappedService = "io.beebeeb.masterkey"             // generic password: the wrapped blob
    static let wrappedAccount = "io.beebeeb.master-key"
    static let algorithm = "eciesEncryptionCofactorVariableIVX963SHA256AESGCM"
    static let stringsService = "io.beebeeb.string-storage"
    static let tokenAccount = "io.beebeeb.sessionToken"
    static let apiBaseAccount = "io.beebeeb.apiBaseUrl"
    static let userIdAccount = "io.beebeeb.session-user-id"
    static let ownerAccount = "io.beebeeb.master-key-owner"
    #if DEBUG
    static let simulatorRawService = "io.beebeeb.masterkey.simulator-software"   // DEBUG + simulator only
    #endif

    /// No prompt. nil = no usable Drive account here.
    static func detect(passApiBase: URL) -> DriveAccount? { nil }

    /// The one system prompt comes from the Secure Enclave key's own access control.
    static func unwrapMasterKey(reason: String) async -> DriveKeyResult { .unavailable }
}
