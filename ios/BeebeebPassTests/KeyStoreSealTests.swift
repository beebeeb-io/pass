import XCTest
import Security
import CryptoKit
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

    // MARK: a real v1 blob, end to end (pass-ios-launch 38)

    /// Answers every request with 200 `[]`: the unlock probe (`GET /v1/pass/vaults`) passes, nothing leaves the process.
    private final class OkFetch: HttpFetch {
        func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply { HttpReply(status: 200, body: "[]") }
        func requestWithHeaders(method: String, path: String, body: String?, token: String?, headers: [String: String]) throws -> HttpReply {
            HttpReply(status: 200, body: "[]")
        }
        func requestBytes(method: String, path: String, body: Data?, contentType: String?, token: String?) throws -> HttpBytesReply {
            HttpBytesReply(status: 200, body: Data())
        }
    }

    private struct Fixture {
        let secret: Data
        let master: Data
        let v1: Data              // the master key sealed with the secret's base64 as the password (the pre-31 enrolment)
        let sealedSession: Data   // the session token sealed under the master key, bound to the device id
        let device = "dev-test-1"
    }

    /// A real v1 blob: an unlocked session holding a random master key seals it with the base64 password path (Argon2id).
    private func makeFixture() throws -> Fixture {
        var sec = [UInt8](repeating: 0, count: 32), mk = [UInt8](repeating: 0, count: 32)
        XCTAssertEqual(SecRandomCopyBytes(kSecRandomDefault, 32, &sec), errSecSuccess)
        XCTAssertEqual(SecRandomCopyBytes(kSecRandomDefault, 32, &mk), errSecSuccess)
        let secret = Data(sec), master = Data(mk)
        let seeder = try PassSession.withMasterKey(fetch: OkFetch(), masterKey: master)
        let v1 = try seeder.sealMasterKey(password: secret.base64EncodedString())
        // The session seal (persist.rs `seal_session`): AES-256-GCM, key = HKDF-SHA256(master, info), aad = device id.
        let key = HKDF<SHA256>.deriveKey(inputKeyMaterial: SymmetricKey(data: master), salt: Data(),
                                         info: Data("beebeeb/pass/web-session/v1".utf8), outputByteCount: 32)
        let box = try AES.GCM.seal(Data("token-1".utf8), using: key, authenticating: Data("dev-test-1".utf8))
        return Fixture(secret: secret, master: master, v1: v1, sealedSession: box.combined!)
    }

    private func openWithStored(_ f: Fixture, _ blob: Data) throws -> PassSession {
        let s = PassSession.signedOut(fetch: OkFetch())
        try s.unlockSecret(sealed: blob, secret: f.secret, sealedSession: f.sealedSession, deviceId: f.device)
        return s
    }

    /// REAL CHECK 1: a real v1 blob opens the vault through `unlockWithSecret`, the stored blob is then v2, and v2 opens.
    func testRealV1BlobOpensThenIsResealedToV2() throws {
        let f = try makeFixture()
        XCTAssertEqual(f.v1.count, 76)
        XCTAssertThrowsError(try openWithStored(f, f.v1)) { XCTAssertTrue(KeyStore.isWrongFormat($0)) }
        putBio(f.v1)
        let s = PassSession.signedOut(fetch: OkFetch())
        try ks.unlockWithSecret(s, slot: .bio, sealed: f.v1, secret: f.secret, sealedSession: f.sealedSession, deviceId: f.device)
        XCTAssertEqual(s.lockState(), "open")
        let stored = try XCTUnwrap(ks.sealedBio)
        XCTAssertEqual(stored.count, 96)
        XCTAssertNotEqual(stored, f.v1)
        XCTAssertEqual(stored.prefix(4), Data([0x62, 0x62, 0x73, 0x02]))   // "bbs" + version 2
        let again = try openWithStored(f, stored)
        XCTAssertEqual(again.lockState(), "open")
    }

    /// REAL CHECK 2a: the v2 seal fails -> the vault still opens, the stored blob is still v1 and still opens.
    func testRealV1FailedSealKeepsV1Openable() throws {
        let f = try makeFixture()
        putBio(f.v1)
        let s = PassSession.signedOut(fetch: OkFetch())
        try ks.unlockWithSecret(s, slot: .bio, sealed: f.v1, secret: f.secret, sealedSession: f.sealedSession, deviceId: f.device,
                                seal: { throw SealFailed() })
        XCTAssertEqual(s.lockState(), "open")
        XCTAssertEqual(ks.sealedBio, f.v1)
        let s2 = PassSession.signedOut(fetch: OkFetch())
        try ks.unlockWithSecret(s2, slot: .bio, sealed: try XCTUnwrap(ks.sealedBio), secret: f.secret,
                                sealedSession: f.sealedSession, deviceId: f.device, seal: { throw SealFailed() })
        XCTAssertEqual(s2.lockState(), "open")
    }

    /// REAL CHECK 2b: the keychain update fails (real v2 sealed, `SecItemUpdate` refused) -> v1 is still stored and opens.
    func testRealV1FailedKeychainUpdateKeepsV1Openable() throws {
        let f = try makeFixture()
        putBio(f.v1)
        let s = PassSession.signedOut(fetch: OkFetch())
        var updateCalled = false
        try ks.unlockWithSecret(s, slot: .bio, sealed: f.v1, secret: f.secret, sealedSession: f.sealedSession, deviceId: f.device,
                                update: { _, _ in updateCalled = true; return false })
        XCTAssertTrue(updateCalled)
        XCTAssertEqual(s.lockState(), "open")
        XCTAssertEqual(ks.sealedBio, f.v1)
        let s2 = PassSession.signedOut(fetch: OkFetch())
        try ks.unlockWithSecret(s2, slot: .bio, sealed: try XCTUnwrap(ks.sealedBio), secret: f.secret,
                                sealedSession: f.sealedSession, deviceId: f.device)
        XCTAssertEqual(s2.lockState(), "open")
    }

    func testWipeZeroesTheBufferItself() {
        var d = Data(repeating: 0xAB, count: 32)
        let copyHolder = d   // a second reference: wipe must still zero the buffer `d` writes through
        KeyStore.wipe(&d)
        XCTAssertEqual(d, Data(repeating: 0, count: 32))
        _ = copyHolder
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

    /// Writes "sealed-bio=<byte count>" to the path in BB_PROOF_OUT (76 = password format, 96 = secret format).
    func testProofReportSealFormat() throws {
        guard let out = ProcessInfo.processInfo.environment["BB_PROOF_OUT"] else { throw XCTSkip("proof driver only") }
        try "sealed-bio=\(KeyStore().sealedBio?.count ?? -1)\n".write(toFile: out, atomically: true, encoding: .utf8)
    }
}
