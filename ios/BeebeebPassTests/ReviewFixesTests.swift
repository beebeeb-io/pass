import XCTest
@testable import Beebeeb_Pass

/// A trap in the vault list on an odd title, or a usage file deleted while the vault is locked, costs the user data.
final class ReviewFixesTests: XCTestCase {
    func testGroupKeyNeverTraps() {
        for t in ["ß", "ﬁsh", "ﬂag", "ŉ", "Zed", "éclair", "1Password", "", "🔑"] { _ = VaultListCache.groupKey(t) }
        XCTAssertEqual(VaultListCache.groupKey("ßtraße"), "SS")
        XCTAssertEqual(VaultListCache.groupKey("apple"), "A")
        XCTAssertEqual(VaultListCache.groupKey("1Password"), "#")
        XCTAssertEqual(VaultListCache.groupKey(""), "#")
    }

    func testOnlyDecodeFailuresDeleteTheUsageFile() {
        XCTAssertTrue(LoginUsage.isDecodeFailure(PassFfiError.Failed(message: "decryption failed")))
        XCTAssertFalse(LoginUsage.isDecodeFailure(PassFfiError.Failed(message: "locked")))
        XCTAssertFalse(LoginUsage.isDecodeFailure(NSError(domain: "x", code: 1)))
    }

    func testAppleDirectImportIsOffByDefault() {
        XCTAssertFalse(CredentialExchange.importEnabled)
        XCTAssertFalse(ImportSource.all.contains(.appleDirect))
    }
}
