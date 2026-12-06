import XCTest
import Security
@testable import Beebeeb_Pass

/// Simulator only: `KeyStore.wipe()` deletes the account and linked Pass keys. On a device those are the real ones,
/// so every test is skipped there before anything is written or deleted.
final class KeyStoreLinkedTests: XCTestCase {
    private let ks = KeyStore()
    private let service = "io.beebeeb.pass.vault"

    override func setUpWithError() throws {
        #if targetEnvironment(simulator)
        ks.wipe()
        #else
        throw XCTSkip("simulator only: these tests write and wipe the Pass keychain items, linked keys included")
        #endif
    }

    // tearDown also runs after a skipped setUp, so the wipe is guarded here too.
    override func tearDown() {
        #if targetEnvironment(simulator)
        ks.wipe()
        #endif
    }

    private func group(_ account: String, service: String? = nil) -> String? {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                kSecAttrService as String: service ?? self.service,
                                kSecAttrAccount as String: account,
                                kSecUseDataProtectionKeychain as String: true,
                                kSecReturnAttributes as String: true,
                                kSecUseAuthenticationUI as String: kSecUseAuthenticationUIFail]
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) != errSecItemNotFound,
              let a = out as? [String: Any] else { return nil }
        return a[kSecAttrAccessGroup as String] as? String
    }

    func testLinkedWriteLandsInPassGroup() {
        ks.saveLinked(session: Data("s".utf8), email: "a@beebeeb.io")
        let g = group("sealed-session")
        XCTAssertNotNil(g)
        XCTAssertTrue(g?.hasSuffix("io.beebeeb.pass.shared") ?? false, "group was \(g ?? "nil")")
        // .userPresence add may fail on a passcode-less simulator; only the group is asserted when it lands.
        if (try? ks.linkedEnable { _ in Data("blob".utf8) }) != nil {
            XCTAssertTrue(group("linked-secret")?.hasSuffix("io.beebeeb.pass.shared") ?? false)
            XCTAssertTrue(group("sealed-linked")?.hasSuffix("io.beebeeb.pass.shared") ?? false)
        }
    }

    func testWipeRemovesLinkedAndSparesDriveItem() {
        let drive: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                    kSecAttrService as String: "io.beebeeb.drive.test",
                                    kSecAttrAccount as String: "pds04-test",
                                    kSecAttrAccessGroup as String: group("sealed-session") ?? "",
                                    kSecUseDataProtectionKeychain as String: true]
        // Drive-shaped item in io.beebeeb.shared: use the app's second group if the entitlement resolves.
        ks.saveLinked(session: Data("s".utf8), email: "a@beebeeb.io")
        let prefix = (group("sealed-session") ?? "").replacingOccurrences(of: "io.beebeeb.pass.shared", with: "")
        var add = drive
        add[kSecAttrAccessGroup as String] = prefix + "io.beebeeb.shared"
        add[kSecValueData as String] = Data("d".utf8)
        let st = SecItemAdd(add as CFDictionary, nil)
        defer { SecItemDelete(add.filter { $0.key != kSecValueData as String } as CFDictionary) }
        _ = try? ks.linkedEnable { _ in Data("blob".utf8) }
        ks.wipe()
        XCTAssertNil(ks.sealedLinked)
        XCTAssertNil(ks.email)
        XCTAssertNil(group("sealed-session"))
        XCTAssertNil(group("linked-secret"))
        if st == errSecSuccess {
            var q = add.filter { $0.key != kSecValueData as String }
            q[kSecReturnAttributes as String] = true
            XCTAssertEqual(SecItemCopyMatching(q as CFDictionary, nil), errSecSuccess)
        }
    }

    func testHasAccount() {
        XCTAssertFalse(ks.hasAccount)
        ks.save(sealed: Data("x".utf8), session: Data("s".utf8), email: "a@beebeeb.io")
        XCTAssertTrue(ks.hasAccount)
        XCTAssertEqual(ks.signInKind, .password)
        ks.wipe()
        XCTAssertFalse(ks.hasAccount)
        if (try? ks.linkedEnable { _ in Data("blob".utf8) }) != nil {
            XCTAssertTrue(ks.hasAccount)
            XCTAssertEqual(ks.signInKind, .drive)
        }
    }
}

/// pass-ios-launch 32: the Face ID and linked secrets reach the seal as their 32 bytes; a password-format blob is told apart.
final class SecretSealTests: XCTestCase {
    func testWrongFormatIsRecognised() {
        XCTAssertTrue(KeyStore.isWrongFormat(PassFfiError.Failed(message: "wrong_format")))
        XCTAssertFalse(KeyStore.isWrongFormat(PassFfiError.Failed(message: "wrong_secret")))
        XCTAssertFalse(KeyStore.isWrongFormat(PassFfiError.Failed(message: "wrong_password")))
    }

    func testLinkedEnableSealsThe32SecretBytes() {
        #if targetEnvironment(simulator)
        let ks = KeyStore()
        ks.wipe(); defer { ks.wipe() }
        var seen = 0
        _ = try? ks.linkedEnable { seen = $0.count; return Data("blob".utf8) }
        XCTAssertEqual(seen, 32)
        #endif
    }
}
