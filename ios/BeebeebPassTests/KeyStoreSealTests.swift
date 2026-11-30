import XCTest
import Security
@testable import Beebeeb_Pass

/// pass-ios-launch 37: the reseal of an old (password-format) Face ID blob into the secret format. A failed seal or a
/// failed keychain update must leave the old blob in place (it still opens); a good one replaces it in place.
/// The blob formats themselves (v1 opens, v2 opens, a flipped header byte fails) are tested in the crate
/// (`secret_seal.rs`); this tests the keychain half. Simulator only: it writes and wipes the Pass items.
final class KeyStoreSealTests: XCTestCase {
    private let ks = KeyStore()
    private let v1 = Data(repeating: 0x11, count: 76)   // a password blob: salt(16) + nonce(12) + 32 + tag(16)
    private let v2 = Data(repeating: 0x22, count: 96)   // a secret blob: header(36) + nonce(12) + 32 + tag(16)

    /// The simulator proof helpers below run against a signed-in account: they must not wipe it.
    private var isProofRun: Bool {
        let e = ProcessInfo.processInfo.environment
        return e["BB_PROOF"] != nil || e["BB_PROOF_OUT"] != nil
    }

    override func setUpWithError() throws {
        if isProofRun { return }
        #if targetEnvironment(simulator)
        ks.wipe()
        #else
        throw XCTSkip("simulator only: these tests write and wipe the Pass keychain items")
        #endif
    }

    override func tearDown() {
        if isProofRun { return }
        #if targetEnvironment(simulator)
        ks.wipe()
        #endif
    }

    private func putBio(_ d: Data) {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                kSecAttrService as String: "io.beebeeb.pass.vault",
                                kSecAttrAccount as String: "sealed-bio",
                                kSecUseDataProtectionKeychain as String: true,
                                kSecValueData as String: d,
                                kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly]
        XCTAssertEqual(SecItemAdd(q as CFDictionary, nil), errSecSuccess)
    }

    private struct SealFailed: Error {}

    func testFailedSealKeepsOldBlob() {
        putBio(v1)
        XCTAssertFalse(ks.resealLegacy(slot: .bio) { throw SealFailed() })
        XCTAssertEqual(ks.sealedBio, v1)
    }

    func testGoodSealReplacesInPlace() {
        putBio(v1)
        XCTAssertTrue(ks.resealLegacy(slot: .bio) { self.v2 })
        XCTAssertEqual(ks.sealedBio, v2)
    }

    func testFailedKeychainUpdateReportsFalseAndWritesNothing() {
        // No item to update: SecItemUpdate fails with errSecItemNotFound; nothing is created and the status is not ignored.
        XCTAssertFalse(ks.resealLegacy(slot: .bio) { self.v2 })
        XCTAssertNil(ks.sealedBio)
    }

    func testWrongFormatClassifier() {
        XCTAssertTrue(KeyStore.isWrongFormat(PassFfiError.Failed(message: "wrong_format")))
        XCTAssertFalse(KeyStore.isWrongFormat(PassFfiError.Failed(message: "wrong_secret")))
    }

    // MARK: simulator proof helpers (skipped unless TEST_RUNNER_BB_PROOF is set; the driver in board/evidence/.../37 runs them)

    /// Not a check: turns the signed-in account's Face ID seal into a password-format blob (the account's own `sealed`
    /// blob, 76 bytes), as an enrolment made before the secret seal holds. The extension must hand over, never ask.
    func testProofMakeSealWrongFormat() throws {
        guard ProcessInfo.processInfo.environment["BB_PROOF"] == "corrupt" else { throw XCTSkip("proof driver only") }
        let k = KeyStore()
        guard let old = k.sealed, old.count == 76 else { return XCTFail("no password blob to copy") }
        XCTAssertTrue(k.proofSetBio(old))
    }

    /// Writes "sealed-bio=<byte count>" to the path in BB_PROOF_OUT (76 = password format, 108 = secret format).
    func testProofReportSealFormat() throws {
        guard let out = ProcessInfo.processInfo.environment["BB_PROOF_OUT"] else { throw XCTSkip("proof driver only") }
        try "sealed-bio=\(KeyStore().sealedBio?.count ?? -1)\n".write(toFile: out, atomically: true, encoding: .utf8)
    }
}
